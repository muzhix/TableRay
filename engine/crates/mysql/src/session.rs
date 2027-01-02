use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use mysql_async::prelude::*;
use mysql_async::{Conn, OptsBuilder, Params, Row, SslOpts, Value};
use tableray_domain::{
    BatchFlow, BatchLimits, BatchSink, BoxFuture, BrowsePageResult, BrowseSpec,
    CancelDispatchOutcome, CapabilityMatrix, ColumnMeta, ConnectionId, DatabaseDriver,
    DatabaseEntry, DriverCancelHandle, DriverDescriptor, DriverSession, EngineError,
    EngineFeatureFlags, EngineKind, EphemeralCredential, ErrorCategory, ExecutionPhase,
    KnownEffect, MultiResultExecutionReport, NamedTypedValue, ObjectIdentity, ObjectSummary,
    RowIdentity, SafetyProfile, SchemaNamespaceEntry, ServerFlavor, ServerVersion,
    SessionConnectRequest, SessionGeneration, SessionPurpose, SqlStatementSpan, SshPolicy,
    SshTunnelSpec, StreamFinishSummary, SupportTier, TableEditCapability, TableKeyInfo,
    TableSchemaSnapshot, TlsPolicy, TransactionState, TypedBatch, TypedRow, TypedValue,
    parse_server_version, probe_support_tier_and_features, validate_sql_identifier,
};
use tableray_transport::{
    TlsClientPlan, TunnelLease, build_tls_client_plan, shared_ssh_tunnel_provider,
    validate_tls_policy_for_host,
};

use crate::decode::{columns_to_meta, decode_row, decode_row_with_threshold};

/// Connection parameters for a single physical MySQL 8.4 session.
#[derive(Debug, Clone)]
pub struct MySqlConnectParams {
    pub connection_id: ConnectionId,
    pub config_revision: u64,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: EphemeralCredential,
    pub database: Option<String>,
    pub tls_policy: TlsPolicy,
    pub ssh_policy: SshPolicy,
    pub ssh_credential: Option<EphemeralCredential>,
    pub safety_profile: SafetyProfile,
}

/// Captured single result set from a MySQL query or stored procedure.
#[derive(Debug, Clone)]
pub struct MySqlResultSet {
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<TypedRow>,
}

/// Outcome of a multi-resultset execution preserving earlier completed sets on partial failure.
#[derive(Debug)]
pub struct MySqlMultiResult {
    pub result_sets: Vec<MySqlResultSet>,
    pub error: Option<EngineError>,
}

/// Compile-time MySQL 8.4 driver implementing `tableray_domain::DatabaseDriver`.
#[derive(Debug, Default)]
pub struct MySqlDriver;

impl DatabaseDriver for MySqlDriver {
    fn descriptor(&self) -> DriverDescriptor {
        crate::descriptor()
    }

    fn connect<'a>(
        &'a self,
        req: SessionConnectRequest,
        session_gen: SessionGeneration,
    ) -> BoxFuture<'a, Result<Box<dyn DriverSession>, EngineError>> {
        Box::pin(async move {
            let purpose = req.purpose;
            let tableray_domain::ConnectionEndpoint::Tcp {
                host,
                port,
                username,
                tls_policy,
                ssh_policy,
                ..
            } = req.endpoint
            else {
                return Err(EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    false,
                    "MySQL 驱动仅支持 TCP 网络连接端点。",
                    "请检查连接配置端点类型是否为 TCP。",
                ));
            };
            let params = MySqlConnectParams {
                connection_id: req.connection_id,
                config_revision: req.config_revision,
                host,
                port,
                user: username,
                password: req.credential,
                database: req.database,
                tls_policy,
                ssh_policy,
                ssh_credential: req.ssh_credential,
                safety_profile: req.safety_profile,
            };
            let session = MySqlSession::connect_with_purpose(params, session_gen, purpose).await?;
            Ok(Box::new(session) as Box<dyn DriverSession>)
        })
    }
}

/// Generation-bound MySQL cancellation handle that verifies `@@server_uuid` before issuing `KILL QUERY`.
struct MySqlCancelHandle {
    connection_id: ConnectionId,
    config_revision: u64,
    host: String,
    port: u16,
    user: String,
    password: EphemeralCredential,
    tls_policy: TlsPolicy,
    ssh_policy: SshPolicy,
    ssh_credential: Option<EphemeralCredential>,
    target_pid: u64,
    expected_server_uuid: String,
    engine_kind: EngineKind,
    session_gen: SessionGeneration,
}

impl DriverCancelHandle for MySqlCancelHandle {
    fn session_gen(&self) -> SessionGeneration {
        self.session_gen
    }

    fn backend_id(&self) -> String {
        format!("mysql:{}:{}", self.expected_server_uuid, self.target_pid)
    }

    fn cancel_in_flight<'a>(&'a self) -> BoxFuture<'a, Result<CancelDispatchOutcome, EngineError>> {
        Box::pin(async move {
            let control_params = MySqlConnectParams {
                connection_id: self.connection_id.clone(),
                config_revision: self.config_revision,
                host: self.host.clone(),
                port: self.port,
                user: self.user.clone(),
                password: self.password.clone(),
                database: None,
                tls_policy: self.tls_policy.clone(),
                ssh_policy: self.ssh_policy.clone(),
                ssh_credential: self.ssh_credential.clone(),
                safety_profile: SafetyProfile::ReadOnlyGuard,
            };
            let mut control = MySqlSession::connect_with_engine_kind(
                control_params,
                self.session_gen,
                SessionPurpose::Control,
                self.engine_kind,
            )
            .await?;

            if !self.expected_server_uuid.is_empty()
                && !control.server_uuid.is_empty()
                && control.server_uuid != self.expected_server_uuid
            {
                let _ = control.close().await;
                return Ok(CancelDispatchOutcome::BlockedByPolicy {
                    reason: "Control session reached a different MySQL server_uuid; refusing KILL QUERY to avoid mis-cancelling another backend.".to_owned(),
                });
            }

            let res = control.kill_query(self.target_pid).await;
            let _ = control.close().await;

            match res {
                Ok(()) => Ok(CancelDispatchOutcome::Dispatched),
                Err(err) if err.server_code == Some(1094) => {
                    // ER_NO_SUCH_THREAD: target thread already finished/exited.
                    Ok(CancelDispatchOutcome::AlreadyFinished)
                }
                Err(err) => Err(err),
            }
        })
    }
}

/// Isolated physical MySQL session bound to a `SessionGeneration`, `ServerVersion`, and `CONNECTION_ID()`.
pub struct MySqlSession {
    pub(crate) conn: Conn,
    engine_kind: EngineKind,
    connection_id: u64,
    server_uuid: String,
    raw_server_version: String,
    parsed_version: Option<ServerVersion>,
    support_tier: SupportTier,
    features: EngineFeatureFlags,
    capability_matrix: CapabilityMatrix,
    account_context: String,
    current_database: Option<String>,
    session_gen: SessionGeneration,
    purpose: SessionPurpose,
    session_tz: String,
    safety_profile: SafetyProfile,
    tx_state: TransactionState,
    protocol_dirty: bool,
    cancel_handle: Arc<MySqlCancelHandle>,
    _tunnel_lease: Option<TunnelLease>,
}

impl MySqlSession {
    pub async fn connect(
        params: MySqlConnectParams,
        session_gen: SessionGeneration,
    ) -> Result<Self, EngineError> {
        Self::connect_with_purpose(params, session_gen, SessionPurpose::Query).await
    }

    pub async fn connect_with_purpose(
        params: MySqlConnectParams,
        session_gen: SessionGeneration,
        purpose: SessionPurpose,
    ) -> Result<Self, EngineError> {
        Self::connect_with_engine_kind(params, session_gen, purpose, EngineKind::MySql).await
    }

    pub async fn connect_with_engine_kind(
        params: MySqlConnectParams,
        session_gen: SessionGeneration,
        purpose: SessionPurpose,
        engine_kind: EngineKind,
    ) -> Result<Self, EngineError> {
        validate_tls_policy_for_host(&params.tls_policy, &params.host)?;
        let tls_plan = build_tls_client_plan(&params.tls_policy)?;

        let control_connection_id = params.connection_id.clone();
        let control_config_revision = params.config_revision;
        let control_host = params.host.clone();
        let control_port = params.port;
        let control_user = params.user.clone();
        let control_password = params.password.clone();
        let control_tls_policy = params.tls_policy.clone();
        let control_ssh_policy = params.ssh_policy.clone();
        let control_ssh_credential = params.ssh_credential.clone();

        let tunnel_lease = match &params.ssh_policy {
            SshPolicy::None => None,
            SshPolicy::OpenSsh {
                bastion_host,
                bastion_port,
                bastion_user,
                identity_file,
                ..
            } => {
                let spec = SshTunnelSpec {
                    connection_id: params.connection_id.clone(),
                    config_revision: params.config_revision,
                    bastion_host: bastion_host.clone(),
                    bastion_port: *bastion_port,
                    bastion_user: bastion_user.clone(),
                    identity_file: identity_file.clone(),
                    target_host: params.host.clone(),
                    target_port: params.port,
                    known_hosts_path: None,
                };
                let lease = shared_ssh_tunnel_provider()
                    .acquire_raii_lease(spec, params.ssh_credential)
                    .await?;
                Some(lease)
            }
        };

        let (dial_host, dial_port, using_tunnel) = match &tunnel_lease {
            Some(lease) => (
                lease.endpoint().local_host.clone(),
                lease.endpoint().local_port,
                true,
            ),
            None => (params.host.clone(), params.port, false),
        };

        let mut opts = OptsBuilder::default()
            .ip_or_hostname(dial_host.clone())
            .tcp_port(dial_port)
            .user(Some(params.user.clone()))
            .pass(Some(params.password.expose_secret().to_owned()));

        if let Some(db) = params.database.as_deref() {
            opts = opts.db_name(Some(db.to_owned()));
        }

        opts = match tls_plan {
            TlsClientPlan::Disabled => opts.ssl_opts(None::<SslOpts>),
            TlsClientPlan::Enabled {
                client_config,
                verify_hostname,
                verify_ca,
                custom_ca_pem,
            } => {
                // Work around mysql_async 0.36.2 bug where `skip_domain_validation` checks
                // `err.to_string().contains("NotValidForName")`, which no longer matches rustls 0.23.
                let mut ssl = SslOpts::default().with_danger_accept_invalid_certs(!verify_ca);

                if verify_ca && !verify_hostname {
                    let verified_san = tableray_transport::verify_mysql_starttls_and_extract_san(
                        &dial_host,
                        dial_port,
                        client_config,
                    )
                    .await?;
                    if let Some(san) = verified_san {
                        ssl = ssl.with_danger_tls_hostname_override(Some(san));
                    } else {
                        ssl = ssl.with_danger_skip_domain_validation(true);
                    }
                } else if using_tunnel && verify_hostname {
                    // Preserve original remote DB hostname for VerifyFull SNI/SAN checks over SSH tunnel.
                    ssl = ssl.with_danger_tls_hostname_override(Some(params.host.clone()));
                } else {
                    ssl = ssl.with_danger_skip_domain_validation(!verify_hostname);
                }

                if let Some(pem) = custom_ca_pem {
                    ssl = ssl
                        .with_disable_built_in_roots(true)
                        .with_root_certs(vec![pem.into_bytes().into()]);
                }
                opts.ssl_opts(Some(ssl))
            }
        };

        // Explicit drop zeroizes handshake credential immediately after OptsBuilder is built.
        drop(params.password);

        let mut conn = tokio::time::timeout(Duration::from_secs(10), Conn::new(opts))
            .await
            .map_err(|_| {
                EngineError::new(
                    ErrorCategory::Network,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    true,
                    "Timed out connecting to MySQL server (10s).",
                    "Verify host reachability, firewall rules, and port.",
                )
            })?
            .map_err(|err| map_mysql_error(&err, ExecutionPhase::Connect, KnownEffect::None))?;

        let initial_db = params.database.clone();

        // 1. Universal handshake probe across MySQL 5.7/8.0/8.4/9.x, MariaDB, and TiDB.
        let (raw_server_version, connection_id, current_user, session_tz): (
            String,
            u64,
            String,
            String,
        ) = conn
            .query_first("SELECT VERSION(), CONNECTION_ID(), CURRENT_USER(), @@SESSION.time_zone")
            .await
            .map_err(|err| map_mysql_error(&err, ExecutionPhase::Connect, KnownEffect::None))?
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    false,
                    "Failed to query MySQL VERSION(), CONNECTION_ID(), CURRENT_USER(), and time_zone.",
                    "Retry establishing the connection.",
                )
            })?;

        let account_context = if current_user.trim().is_empty() {
            format!("{}@{}:{}", params.user, params.host, params.port)
        } else {
            current_user
        };
        let parsed_version = parse_server_version(engine_kind, &raw_server_version);
        let (support_tier, features, _) =
            probe_support_tier_and_features(engine_kind, parsed_version.as_ref());

        // 2. Instance identity probe (never queries @@GLOBAL.server_uuid on MariaDB/variants).
        let server_uuid = probe_instance_identity(&mut conn, parsed_version.as_ref()).await;

        // 3. Version-routed ReadOnlyGuard enforcement (`tx_read_only` < 5.7.20 vs `transaction_read_only`).
        let ro_var = read_only_var_name(parsed_version.as_ref());
        let mut server_read_only_enforced = false;
        if params.safety_profile == SafetyProfile::ReadOnlyGuard
            && purpose != SessionPurpose::Control
        {
            let set_sql = format!("SET SESSION {ro_var} = ON");
            conn.query_drop(set_sql)
                .await
                .map_err(|err| map_mysql_error(&err, ExecutionPhase::Connect, KnownEffect::None))?;
            let verify_sql = format!("SELECT @@SESSION.{ro_var}");
            let ro_flag: Option<u8> = conn
                .query_first(verify_sql)
                .await
                .map_err(|err| map_mysql_error(&err, ExecutionPhase::Connect, KnownEffect::None))?;
            if ro_flag != Some(1) {
                return Err(EngineError::new(
                    ErrorCategory::Permission,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    false,
                    format!(
                        "ReadOnlyGuard verification failed: MySQL session did not activate {ro_var}=ON."
                    ),
                    "Aborting connection to avoid unprotected writes.",
                ));
            }
            server_read_only_enforced = true;
        } else if purpose != SessionPurpose::Control {
            let check_sql = format!("SELECT COALESCE(@@SESSION.{ro_var}, 0)");
            let ro_flag: Option<u8> = conn.query_first(check_sql).await.ok().flatten();
            server_read_only_enforced = ro_flag == Some(1);
        }

        let capability_matrix = CapabilityMatrix::derive_from_probe(
            engine_kind,
            raw_server_version.clone(),
            parsed_version.clone(),
            account_context.clone(),
            params.safety_profile,
            server_read_only_enforced,
            Vec::new(),
        );

        let cancel_handle = Arc::new(MySqlCancelHandle {
            connection_id: control_connection_id,
            config_revision: control_config_revision,
            host: control_host,
            port: control_port,
            user: control_user,
            password: control_password,
            tls_policy: control_tls_policy,
            ssh_policy: control_ssh_policy,
            ssh_credential: control_ssh_credential,
            target_pid: connection_id,
            expected_server_uuid: server_uuid.clone(),
            engine_kind,
            session_gen,
        });

        tracing::info!(
            phase = "connect",
            session_gen = session_gen.0,
            mysql_pid = connection_id,
            support_tier = ?support_tier,
            "MySQL session established"
        );

        Ok(Self {
            conn,
            engine_kind,
            connection_id,
            server_uuid,
            raw_server_version,
            parsed_version,
            support_tier,
            features,
            capability_matrix,
            account_context,
            current_database: initial_db,
            session_gen,
            purpose,
            session_tz,
            safety_profile: params.safety_profile,
            tx_state: TransactionState::AutoCommit,
            protocol_dirty: false,
            cancel_handle,
            _tunnel_lease: tunnel_lease,
        })
    }

    #[must_use]
    pub const fn connection_id(&self) -> u64 {
        self.connection_id
    }

    #[must_use]
    pub const fn session_gen(&self) -> SessionGeneration {
        self.session_gen
    }

    #[must_use]
    pub fn session_tz(&self) -> &str {
        &self.session_tz
    }

    #[must_use]
    pub const fn safety_profile(&self) -> SafetyProfile {
        self.safety_profile
    }

    /// Queries the active TLS cipher on this session (`""` when plaintext).
    pub async fn ssl_cipher(&mut self) -> Result<String, EngineError> {
        let row: Option<(String, String)> = self
            .conn
            .query_first("SHOW SESSION STATUS LIKE 'Ssl_cipher'")
            .await
            .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
        Ok(row.map(|(_, val)| val).unwrap_or_default())
    }

    /// Executes a SQL statement (including stored procedures returning multiple result sets),
    /// preserving any completed earlier result sets if a subsequent result set returns an error.
    pub async fn query_multi(&mut self, sql: &str) -> Result<MySqlMultiResult, EngineError> {
        let mut result_sets = Vec::new();
        let mut query_result =
            self.conn.query_iter(sql).await.map_err(|err| {
                map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::Unknown)
            })?;

        let session_tz = self.session_tz.clone();
        let mut partial_err: Option<EngineError> = None;

        while !query_result.is_empty() {
            let cols = columns_to_meta(query_result.columns_ref());
            let mut rows = Vec::new();

            if let Some(mut row_stream) = query_result.stream::<Row>().await.map_err(|err| {
                map_mysql_error(&err, ExecutionPhase::Stream, KnownEffect::Partial)
            })? {
                while let Some(item) = row_stream.next().await {
                    match item {
                        Ok(raw_row) => rows.push(decode_row(&raw_row, &session_tz)),
                        Err(err) => {
                            partial_err = Some(map_mysql_error(
                                &err,
                                ExecutionPhase::Stream,
                                KnownEffect::Partial,
                            ));
                            break;
                        }
                    }
                }
            }

            if !cols.is_empty() || !rows.is_empty() {
                result_sets.push(MySqlResultSet {
                    columns: cols,
                    rows,
                });
            }

            if partial_err.is_some() {
                break;
            }
        }

        if partial_err.is_none()
            && let Err(err) = query_result.drop_result().await
        {
            partial_err = Some(map_mysql_error(
                &err,
                ExecutionPhase::Stream,
                KnownEffect::Partial,
            ));
        }

        Ok(MySqlMultiResult {
            result_sets,
            error: partial_err,
        })
    }

    /// Issues a server-side `KILL QUERY <target_pid>` from a dedicated `Control` session.
    pub async fn kill_query(&mut self, target_pid: u64) -> Result<(), EngineError> {
        self.conn
            .query_drop(format!("KILL QUERY {target_pid}"))
            .await
            .map_err(|err| map_mysql_error(&err, ExecutionPhase::Cancel, KnownEffect::Unknown))
    }

    pub async fn close(self) -> Result<(), EngineError> {
        self.conn
            .disconnect()
            .await
            .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))
    }
}

impl DriverSession for MySqlSession {
    fn engine_kind(&self) -> EngineKind {
        self.engine_kind
    }

    fn session_gen(&self) -> SessionGeneration {
        self.session_gen
    }

    fn purpose(&self) -> SessionPurpose {
        self.purpose
    }

    fn session_tz(&self) -> &str {
        &self.session_tz
    }

    fn backend_id(&self) -> String {
        format!("mysql:{}:{}", self.server_uuid, self.connection_id)
    }

    fn transaction_state(&self) -> TransactionState {
        self.tx_state
    }

    fn current_database(&self) -> Option<String> {
        self.current_database.clone()
    }

    fn current_search_path(&self) -> Option<String> {
        None
    }

    fn cancel_handle(&self) -> Arc<dyn DriverCancelHandle> {
        Arc::clone(&self.cancel_handle) as Arc<dyn DriverCancelHandle>
    }

    fn cached_capability_matrix(&self) -> Option<CapabilityMatrix> {
        Some(self.capability_matrix.clone())
    }

    fn inspect_capabilities<'a>(
        &'a mut self,
    ) -> BoxFuture<'a, Result<CapabilityMatrix, EngineError>> {
        Box::pin(async move {
            let matrix = crate::metadata::inspect_capabilities(
                &mut self.conn,
                self.engine_kind,
                self.safety_profile,
                &self.raw_server_version,
                self.parsed_version.as_ref(),
            )
            .await?;
            self.capability_matrix = matrix.clone();
            Ok(matrix)
        })
    }

    fn list_databases<'a>(&'a mut self) -> BoxFuture<'a, Result<Vec<DatabaseEntry>, EngineError>> {
        Box::pin(async move { crate::metadata::list_databases(&mut self.conn).await })
    }

    fn list_schemas<'a>(
        &'a mut self,
        _database: &'a str,
    ) -> BoxFuture<'a, Result<Vec<SchemaNamespaceEntry>, EngineError>> {
        Box::pin(async move { Ok(Vec::new()) })
    }

    fn list_objects<'a>(
        &'a mut self,
        connection_id: &'a ConnectionId,
        config_revision: u64,
        database: &'a str,
        _schema: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Vec<ObjectSummary>, EngineError>> {
        Box::pin(async move {
            crate::metadata::list_objects(
                &mut self.conn,
                connection_id,
                config_revision,
                &self.account_context,
                database,
            )
            .await
        })
    }

    fn describe_table_keys<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableKeyInfo, EngineError>> {
        Box::pin(async move { crate::metadata::describe_table_keys(&mut self.conn, target).await })
    }

    fn describe_table_edit_capability<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableEditCapability, EngineError>> {
        Box::pin(async move {
            crate::metadata::describe_table_edit_capability(
                &mut self.conn,
                target,
                self.safety_profile,
                self.parsed_version.as_ref(),
                self.support_tier,
            )
            .await
        })
    }

    fn table_exists<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<bool, EngineError>> {
        Box::pin(async move { crate::schema::table_exists(&mut self.conn, target).await })
    }

    fn capture_table_schema_snapshot<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableSchemaSnapshot, EngineError>> {
        Box::pin(async move {
            let is_mariadb =
                crate::adapter::is_mariadb_context(self.engine_kind, self.parsed_version.as_ref());
            crate::schema::capture_table_schema_snapshot(
                &mut self.conn,
                target,
                self.engine_kind,
                is_mariadb,
                &self.raw_server_version,
                &self.features,
            )
            .await
        })
    }

    fn capture_database_schema_snapshot<'a>(
        &'a mut self,
        endpoint: &'a tableray_domain::CompareEndpointIdentity,
        display: &'a tableray_domain::CompareEndpointDisplay,
        scope: &'a tableray_domain::SnapshotScopeKind,
    ) -> BoxFuture<'a, Result<tableray_domain::DatabaseSchemaSnapshot, EngineError>> {
        Box::pin(async move {
            crate::schema::capture_database_schema_snapshot(
                &mut self.conn,
                endpoint,
                display,
                scope,
                &self.raw_server_version,
                &self.features,
            )
            .await
        })
    }

    fn execute_ddl_step<'a>(&'a mut self, sql: &'a str) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async move { crate::schema::execute_ddl_step(&mut self.conn, sql).await })
    }

    fn browse_table<'a>(
        &'a mut self,
        spec: &'a BrowseSpec,
        key_info: &'a TableKeyInfo,
        preview_threshold: usize,
    ) -> BoxFuture<'a, Result<BrowsePageResult, EngineError>> {
        Box::pin(async move {
            crate::metadata::browse_table(
                &mut self.conn,
                &self.session_tz,
                spec,
                key_info,
                preview_threshold,
            )
            .await
        })
    }

    fn execute_statements_multi<'a>(
        &'a mut self,
        statements: &'a [SqlStatementSpan],
        row_cap: Option<u64>,
        preview_threshold: usize,
    ) -> BoxFuture<'a, Result<MultiResultExecutionReport, EngineError>> {
        Box::pin(async move {
            let report = crate::metadata::execute_statements_multi(
                &mut self.conn,
                &self.session_tz,
                statements,
                row_cap,
                preview_threshold,
                &mut self.tx_state,
                &mut self.protocol_dirty,
            )
            .await?;
            if let Some(ref db) = report.current_database {
                self.current_database = Some(db.clone());
            }
            Ok(report)
        })
    }

    fn commit_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<TransactionState, EngineError>> {
        Box::pin(async move {
            self.conn.query_drop("COMMIT").await.map_err(|err| {
                map_mysql_error(&err, ExecutionPhase::Commit, KnownEffect::Unknown)
            })?;
            if let Some(db) = crate::metadata::query_mysql_current_database(&mut self.conn).await {
                self.current_database = Some(db);
            }
            self.tx_state = TransactionState::AutoCommit;
            Ok(self.tx_state)
        })
    }

    fn rollback_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<TransactionState, EngineError>> {
        Box::pin(async move {
            self.conn
                .query_drop("ROLLBACK")
                .await
                .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
            if let Some(db) = crate::metadata::query_mysql_current_database(&mut self.conn).await {
                self.current_database = Some(db);
            }
            self.tx_state = TransactionState::AutoCommit;
            Ok(self.tx_state)
        })
    }

    fn execute_streaming<'a>(
        &'a mut self,
        sql: &'a str,
        limits: BatchLimits,
        sink: &'a mut dyn BatchSink,
    ) -> BoxFuture<'a, Result<StreamFinishSummary, EngineError>> {
        Box::pin(async move {
            let row_cap = limits.max_rows.clamp(1, 512);
            let byte_cap = limits.max_bytes.clamp(1024, 1024 * 1024);
            let session_tz = self.session_tz.clone();

            let mut query_result = self.conn.query_iter(sql).await.map_err(|err| {
                let mapped = map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None);
                if mapped.category == ErrorCategory::Network
                    || mapped.category == ErrorCategory::Protocol
                {
                    self.protocol_dirty = true;
                }
                mapped
            })?;

            let cols = columns_to_meta(query_result.columns_ref());
            let mut batch_seq: u64 = 0;
            let mut total_rows: u64 = 0;
            let mut truncated = false;
            let mut cancelled = false;
            let mut pending_rows: Vec<TypedRow> = Vec::with_capacity(row_cap.min(64));
            let mut pending_bytes: usize = 0;
            let mut stop_early = false;

            if let Some(mut row_stream) = query_result.stream::<Row>().await.map_err(|err| {
                self.protocol_dirty = true;
                map_mysql_error(&err, ExecutionPhase::Stream, KnownEffect::Partial)
            })? {
                while let Some(item) = row_stream.next().await {
                    let raw_row = match item {
                        Ok(r) => r,
                        Err(err) => {
                            let mapped =
                                map_mysql_error(&err, ExecutionPhase::Stream, KnownEffect::Partial);
                            if mapped.category != ErrorCategory::Cancelled {
                                self.protocol_dirty = true;
                            }
                            return Err(mapped);
                        }
                    };

                    if let Some(max_total) = limits.max_total_rows
                        && total_rows >= max_total
                    {
                        truncated = true;
                        stop_early = true;
                        break;
                    }

                    let typed_row = decode_row_with_threshold(
                        &raw_row,
                        &session_tz,
                        limits.preview_threshold_bytes,
                    );
                    let row_bytes = typed_row.approx_byte_len();

                    if !pending_rows.is_empty()
                        && (pending_rows.len() >= row_cap
                            || pending_bytes.saturating_add(row_bytes) > byte_cap)
                    {
                        let batch = TypedBatch {
                            batch_seq,
                            columns: if batch_seq == 0 {
                                cols.clone()
                            } else {
                                Vec::new()
                            },
                            rows: std::mem::take(&mut pending_rows),
                            approx_bytes: pending_bytes as u64,
                            is_last: false,
                        };
                        batch_seq += 1;
                        pending_bytes = 0;

                        match sink.send_batch(batch).await? {
                            BatchFlow::Continue => {}
                            BatchFlow::StopTruncated => {
                                truncated = true;
                                stop_early = true;
                                break;
                            }
                            BatchFlow::StopCancelled => {
                                cancelled = true;
                                stop_early = true;
                                break;
                            }
                        }
                    }

                    pending_bytes = pending_bytes.saturating_add(row_bytes);
                    pending_rows.push(typed_row);
                    total_rows += 1;
                }
            }

            // Emit final batch (including empty-table column metadata when 0 rows arrived).
            if !cancelled && (!pending_rows.is_empty() || batch_seq == 0) {
                let final_batch = TypedBatch {
                    batch_seq,
                    columns: if batch_seq == 0 { cols } else { Vec::new() },
                    rows: pending_rows,
                    approx_bytes: pending_bytes as u64,
                    is_last: true,
                };
                match sink.send_batch(final_batch).await? {
                    BatchFlow::Continue => {}
                    BatchFlow::StopTruncated => {
                        truncated = true;
                        stop_early = true;
                    }
                    BatchFlow::StopCancelled => {
                        cancelled = true;
                        stop_early = true;
                    }
                }
            }

            // Drain remaining protocol packets with a strict timeout on early stop.
            if stop_early {
                let drain =
                    tokio::time::timeout(Duration::from_millis(400), query_result.drop_result())
                        .await;
                match drain {
                    Ok(Ok(())) => {}
                    _ => {
                        self.protocol_dirty = true;
                    }
                }
            } else if let Err(err) = query_result.drop_result().await {
                let mapped = map_mysql_error(&err, ExecutionPhase::Stream, KnownEffect::Partial);
                if mapped.category != ErrorCategory::Cancelled {
                    self.protocol_dirty = true;
                }
                return Err(mapped);
            }

            Ok(StreamFinishSummary {
                total_rows,
                truncated,
                cancelled,
                protocol_dirty: self.protocol_dirty,
            })
        })
    }

    fn fetch_cell_full_value<'a>(
        &'a mut self,
        row_id: &'a RowIdentity,
        column_name: &'a str,
        max_bytes: usize,
    ) -> BoxFuture<'a, Result<TypedValue, EngineError>> {
        Box::pin(async move {
            if row_id.pk_values.is_empty() {
                return Err(EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    "Cannot fetch full cell value without primary key RowIdentity.",
                    "Only tables with a primary key support on-demand cell reload.",
                ));
            }
            validate_sql_identifier(&row_id.target.database, "database")?;
            validate_sql_identifier(&row_id.target.object_name, "table")?;
            validate_sql_identifier(column_name, "column")?;

            let mut where_clauses = Vec::with_capacity(row_id.pk_values.len());
            let mut params = Vec::with_capacity(row_id.pk_values.len());
            for pk in &row_id.pk_values {
                validate_sql_identifier(&pk.column_name, "primary key column")?;
                where_clauses.push(format!("{} = ?", quote_mysql_ident(&pk.column_name)));
                params.push(typed_value_to_mysql_param(&pk.value)?);
            }

            let sql = format!(
                "SELECT {} FROM {}.{} WHERE {} LIMIT 1",
                quote_mysql_ident(column_name),
                quote_mysql_ident(&row_id.target.database),
                quote_mysql_ident(&row_id.target.object_name),
                where_clauses.join(" AND ")
            );

            let row: Option<Row> = self
                .conn
                .exec_first(sql, Params::Positional(params))
                .await
                .map_err(|err| {
                    map_mysql_error(&err, ExecutionPhase::Readback, KnownEffect::None)
                })?;

            let Some(raw_row) = row else {
                return Err(EngineError::new(
                    ErrorCategory::Conflict,
                    ExecutionPhase::Readback,
                    KnownEffect::None,
                    false,
                    "Target row no longer exists when fetching full cell value.",
                    "Refresh the table to view the latest rows.",
                ));
            };

            let decoded = decode_row_with_threshold(&raw_row, &self.session_tz, usize::MAX);
            let value = decoded
                .values
                .into_iter()
                .next()
                .unwrap_or(TypedValue::Null);

            let byte_size = value.approx_byte_len();
            if byte_size > max_bytes.saturating_add(64) {
                return Err(EngineError::new(
                    ErrorCategory::Constraint,
                    ExecutionPhase::Readback,
                    KnownEffect::None,
                    false,
                    format!(
                        "Cell payload ({byte_size} bytes) exceeds on-demand fetch ceiling ({max_bytes} bytes)."
                    ),
                    "Export the row or column to a local file instead of loading inline.",
                ));
            }

            Ok(value)
        })
    }

    fn begin_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async move {
            crate::apply::begin_apply_tx(&mut self.conn).await?;
            self.tx_state = TransactionState::InTransaction;
            Ok(())
        })
    }

    fn lock_and_read_row_for_update<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        row_identity: &'a RowIdentity,
        columns_to_read: &'a [String],
    ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>> {
        Box::pin(async move {
            crate::apply::read_row_by_pk(
                &mut self.conn,
                &self.session_tz,
                target,
                row_identity,
                columns_to_read,
                true,
            )
            .await
        })
    }

    fn read_row_by_pk_readonly<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        row_identity: &'a RowIdentity,
        columns_to_read: &'a [String],
    ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>> {
        Box::pin(async move {
            crate::apply::read_row_by_pk(
                &mut self.conn,
                &self.session_tz,
                target,
                row_identity,
                columns_to_read,
                false,
            )
            .await
        })
    }

    fn execute_row_update<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        row_identity: &'a RowIdentity,
        changed_cells: &'a [NamedTypedValue],
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        Box::pin(async move {
            crate::apply::execute_row_update(&mut self.conn, target, row_identity, changed_cells)
                .await
        })
    }

    fn execute_row_delete<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        row_identity: &'a RowIdentity,
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        Box::pin(async move {
            crate::apply::execute_row_delete(&mut self.conn, target, row_identity).await
        })
    }

    fn execute_row_insert<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        cells: &'a [NamedTypedValue],
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        Box::pin(
            async move { crate::apply::execute_row_insert(&mut self.conn, target, cells).await },
        )
    }

    fn execute_batch_insert<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        column_names: &'a [String],
        rows: &'a [Vec<TypedValue>],
        conflict_strategy: tableray_domain::ImportConflictStrategy,
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        Box::pin(async move {
            crate::apply::execute_batch_insert(
                &mut self.conn,
                target,
                column_names,
                rows,
                conflict_strategy,
            )
            .await
        })
    }

    fn commit_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async move {
            let res = crate::apply::commit_apply_tx(&mut self.conn).await;
            if res.is_ok() {
                self.tx_state = TransactionState::AutoCommit;
            } else {
                self.protocol_dirty = true;
            }
            res
        })
    }

    fn rollback_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async move {
            let res = crate::apply::rollback_apply_tx(&mut self.conn).await;
            self.tx_state = TransactionState::AutoCommit;
            res
        })
    }

    fn probe_reusable<'a>(&'a mut self) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            if self.protocol_dirty {
                return false;
            }
            match tokio::time::timeout(
                Duration::from_secs(2),
                self.conn.query_first::<u8, _>("SELECT 1"),
            )
            .await
            {
                Ok(Ok(Some(1))) => true,
                _ => {
                    self.protocol_dirty = true;
                    false
                }
            }
        })
    }

    fn close(self: Box<Self>) -> BoxFuture<'static, Result<(), EngineError>> {
        Box::pin(async move { (*self).close().await })
    }
}

/// Returns the MySQL session read-only variable name safe for the detected version (`ME1-04`).
/// MySQL < 5.7.20 only exposes `tx_read_only`; 5.7.20+ / 8.0 / 8.4 / 9.x / MariaDB expose `transaction_read_only`.
#[must_use]
pub(crate) fn read_only_var_name(version: Option<&ServerVersion>) -> &'static str {
    if let Some(v) = version
        && v.flavor == ServerFlavor::MySqlOfficial
        && (v.major, v.minor, v.patch) < (5, 7, 20)
    {
        return "tx_read_only";
    }
    "transaction_read_only"
}

/// Probes a stable server instance identity for `KILL QUERY` verification without crashing on MariaDB.
async fn probe_instance_identity(conn: &mut Conn, version: Option<&ServerVersion>) -> String {
    let try_server_uuid =
        version.is_some_and(|v| v.flavor == ServerFlavor::MySqlOfficial && v.major >= 5);
    if try_server_uuid
        && let Ok(Some(uuid)) = conn
            .query_first::<String, _>("SELECT COALESCE(@@GLOBAL.server_uuid, '')")
            .await
        && !uuid.trim().is_empty()
    {
        return uuid;
    }
    if let Ok(Some(sid)) = conn
        .query_first::<String, _>("SELECT CONCAT('sid:', @@GLOBAL.server_id)")
        .await
    {
        return sid;
    }
    String::new()
}

pub(crate) fn quote_mysql_ident(ident: &str) -> String {
    format!("`{}`", ident.replace('`', "``"))
}

pub(crate) fn typed_value_to_mysql_param(val: &TypedValue) -> Result<Value, EngineError> {
    match val {
        TypedValue::Int64(v) => Ok(Value::Int(*v)),
        TypedValue::UInt64(v) => Ok(Value::UInt(*v)),
        TypedValue::Decimal { raw, .. } => Ok(Value::Bytes(raw.as_bytes().to_vec())),
        TypedValue::Text(s) => Ok(Value::Bytes(s.as_bytes().to_vec())),
        TypedValue::EmptyString => Ok(Value::Bytes(Vec::new())),
        TypedValue::Temporal { raw, .. } => Ok(Value::Bytes(raw.as_bytes().to_vec())),
        TypedValue::Blob { bytes, .. } => Ok(Value::Bytes(bytes.clone())),
        TypedValue::Unknown { raw_bytes, .. } => Ok(Value::Bytes(raw_bytes.clone())),
        TypedValue::Null | TypedValue::Unloaded { .. } | TypedValue::DbDefault => {
            Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "Primary key value cannot be Null, Unloaded, or DbDefault.",
                "Reload the row before fetching full cell values.",
            ))
        }
    }
}

pub(crate) fn map_mysql_error(
    err: &mysql_async::Error,
    phase: ExecutionPhase,
    known_effect: KnownEffect,
) -> EngineError {
    match err {
        mysql_async::Error::Server(srv) => {
            let msg_lower = srv.message.to_ascii_lowercase();
            let is_auth_plugin_mismatch = matches!(srv.code, 1251 | 2059)
                || msg_lower.contains("caching_sha2_password")
                || msg_lower.contains("mysql_native_password")
                || msg_lower.contains("authentication plugin");
            let category = if is_auth_plugin_mismatch {
                ErrorCategory::Auth
            } else {
                match srv.code {
                    1045 | 1698 | 2061 => ErrorCategory::Auth,
                    1044 | 1142 | 1143 | 1227 | 1792 => ErrorCategory::Permission,
                    1064 => ErrorCategory::Syntax,
                    1062 | 1451 | 1452 => ErrorCategory::Constraint,
                    1317 | 1969 => ErrorCategory::Cancelled,
                    _ => ErrorCategory::Protocol,
                }
            };
            let next_action = if is_auth_plugin_mismatch {
                "检测到 MySQL 认证插件不匹配（如 caching_sha2_password / mysql_native_password）；请确认服务端认证插件配置，或在开启 TLS 后重试（TableRay 绝不静默降级 TLS）。"
            } else {
                "Inspect the MySQL error code and verify permissions or statement syntax."
            };
            EngineError::new(
                category,
                phase,
                known_effect,
                false,
                format!("MySQL error {} ({}): {}", srv.code, srv.state, srv.message),
                next_action,
            )
            .with_server_meta(
                Some(u32::from(srv.code)),
                Some(srv.state.clone()),
                err.to_string(),
            )
        }
        mysql_async::Error::Io(_) | mysql_async::Error::Other(_) => {
            let err_lower = err.to_string().to_ascii_lowercase();
            let is_auth_plugin = err_lower.contains("caching_sha2_password")
                || err_lower.contains("mysql_native_password")
                || err_lower.contains("authentication plugin");
            if is_auth_plugin {
                return EngineError::new(
                    ErrorCategory::Auth,
                    phase,
                    known_effect,
                    false,
                    format!("MySQL 认证插件握手失败: {err}"),
                    "请检查账号使用的认证插件（MySQL 5.7/8.0/8.4 间默认插件存在差异），或启用 TLS 传输加密后重试。",
                );
            }
            let is_tls_version = err_lower.contains("protocolversion")
                || err_lower.contains("tls")
                || err_lower.contains("ssl")
                || err_lower.contains("handshakefailure");
            let next_action = if is_tls_version {
                "TLS 握手失败：请核对服务端最低 TLS 协议版本（MySQL 5.7 旧实例可能仅支持 TLS 1.2 以下或自签名证书）、自定义 CA 与 TLS 档位（TableRay 绝不静默降级 TLS）。"
            } else {
                "Verify host reachability, TLS policy, and server certificates."
            };
            EngineError::new(
                ErrorCategory::Network,
                phase,
                known_effect,
                false,
                format!("MySQL transport/TLS error: {err}"),
                next_action,
            )
        }
        _ => EngineError::new(
            ErrorCategory::Protocol,
            phase,
            known_effect,
            false,
            format!("MySQL driver error: {err}"),
            "Review connection parameters and retry.",
        ),
    }
}
