use std::sync::Arc;
use std::time::Duration;

use futures_util::TryStreamExt;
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
    parse_postgres_server_version, probe_support_tier_and_features, validate_sql_identifier,
};
use tableray_transport::{
    TlsClientPlan, TunnelLease, build_tls_client_plan, shared_ssh_tunnel_provider,
    validate_tls_policy_for_host,
};
use tokio::task::JoinHandle;
use tokio_postgres::config::SslMode;
use tokio_postgres::types::ToSql;
use tokio_postgres::{CancelToken, Client, Config, NoTls};
use tokio_postgres_rustls::MakeRustlsConnect;

use crate::decode::{columns_to_meta, decode_row, decode_row_with_threshold};

/// Connection parameters for a single physical PostgreSQL 17 session.
#[derive(Debug, Clone)]
pub struct PostgresConnectParams {
    pub connection_id: ConnectionId,
    pub config_revision: u64,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: EphemeralCredential,
    pub database: String,
    pub tls_policy: TlsPolicy,
    pub ssh_policy: SshPolicy,
    pub ssh_credential: Option<EphemeralCredential>,
    pub safety_profile: SafetyProfile,
}

/// Captured Extended Query result set from PostgreSQL 17.
#[derive(Debug, Clone)]
pub struct PostgresResultSet {
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<TypedRow>,
}

/// Compile-time PostgreSQL 17 driver implementing `tableray_domain::DatabaseDriver`.
#[derive(Debug, Default)]
pub struct PostgresDriver;

impl DatabaseDriver for PostgresDriver {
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
                    "PostgreSQL 驱动仅支持 TCP 网络连接端点。",
                    "请检查连接配置端点类型是否为 TCP。",
                ));
            };
            let params = PostgresConnectParams {
                connection_id: req.connection_id,
                config_revision: req.config_revision,
                host,
                port,
                user: username,
                password: req.credential,
                database: req
                    .database
                    .filter(|db| !db.trim().is_empty())
                    .unwrap_or_else(|| "postgres".to_owned()),
                tls_policy,
                ssh_policy,
                ssh_credential: req.ssh_credential,
                safety_profile: req.safety_profile,
            };
            let session =
                PostgresSession::connect_with_purpose(params, session_gen, purpose).await?;
            Ok(Box::new(session) as Box<dyn DriverSession>)
        })
    }
}

/// Isolated physical PostgreSQL session bound to `SessionGeneration`, `ServerVersion`,
/// `pg_backend_pid()`, native protocol `CancelToken`, and four-state `TransactionState`.
pub struct PostgresSession {
    client: Client,
    conn_task: JoinHandle<()>,
    engine_kind: EngineKind,
    backend_pid: i32,
    short_server_version: String,
    parsed_version: Option<ServerVersion>,
    server_flavor: ServerFlavor,
    support_tier: SupportTier,
    features: EngineFeatureFlags,
    capability_matrix: CapabilityMatrix,
    account_context: String,
    current_database: String,
    current_search_path: Option<String>,
    session_gen: SessionGeneration,
    purpose: SessionPurpose,
    session_tz: String,
    tls_plan: TlsClientPlan,
    safety_profile: SafetyProfile,
    tx_state: TransactionState,
    protocol_dirty: bool,
    remote_host: String,
    _tunnel_lease: Option<TunnelLease>,
}

impl PostgresSession {
    pub async fn connect(
        params: PostgresConnectParams,
        session_gen: SessionGeneration,
    ) -> Result<Self, EngineError> {
        Self::connect_with_purpose(params, session_gen, SessionPurpose::Query).await
    }

    pub async fn connect_with_purpose(
        params: PostgresConnectParams,
        session_gen: SessionGeneration,
        purpose: SessionPurpose,
    ) -> Result<Self, EngineError> {
        Self::connect_with_engine_kind(params, session_gen, purpose, EngineKind::Postgres).await
    }

    pub async fn connect_with_engine_kind(
        params: PostgresConnectParams,
        session_gen: SessionGeneration,
        purpose: SessionPurpose,
        engine_kind: EngineKind,
    ) -> Result<Self, EngineError> {
        validate_tls_policy_for_host(&params.tls_policy, &params.host)?;
        let tls_plan = build_tls_client_plan(&params.tls_policy)?;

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

        let mut cfg = Config::new();
        cfg.host(&params.host)
            .port(params.port)
            .user(&params.user)
            .password(params.password.expose_secret())
            .dbname(&params.database)
            .connect_timeout(Duration::from_secs(10));

        // Explicit drop zeroizes ephemeral credential memory immediately after Config is populated.
        drop(params.password);

        let (client, conn_task) = match (&tls_plan, &tunnel_lease) {
            (TlsClientPlan::Disabled, None) => {
                cfg.ssl_mode(SslMode::Disable);
                let (client, connection) =
                    tokio::time::timeout(Duration::from_secs(10), cfg.connect(NoTls))
                        .await
                        .map_err(|_| connect_timeout_err())?
                        .map_err(|err| {
                            map_pg_error(&err, ExecutionPhase::Connect, KnownEffect::None)
                        })?;
                let task = tokio::spawn(async move {
                    if let Err(err) = connection.await {
                        tracing::debug!(
                            phase = "connection_task",
                            "PG plaintext connection closed: {err}"
                        );
                    }
                });
                (client, task)
            }
            (TlsClientPlan::Disabled, Some(lease)) => {
                cfg.ssl_mode(SslMode::Disable);
                let stream = tokio::time::timeout(
                    Duration::from_secs(10),
                    tokio::net::TcpStream::connect((
                        lease.endpoint().local_host.as_str(),
                        lease.endpoint().local_port,
                    )),
                )
                .await
                .map_err(|_| connect_timeout_err())?
                .map_err(|err| {
                    EngineError::new(
                        ErrorCategory::Network,
                        ExecutionPhase::Connect,
                        KnownEffect::None,
                        true,
                        format!("无法连接到本地 SSH 隧道端点: {err}"),
                        "请检查 SSH 隧道状态后重试。",
                    )
                })?;
                let (client, connection) =
                    tokio::time::timeout(Duration::from_secs(10), cfg.connect_raw(stream, NoTls))
                        .await
                        .map_err(|_| connect_timeout_err())?
                        .map_err(|err| {
                            map_pg_error(&err, ExecutionPhase::Connect, KnownEffect::None)
                        })?;
                let task = tokio::spawn(async move {
                    if let Err(err) = connection.await {
                        tracing::debug!(
                            phase = "connection_task",
                            "PG SSH-tunnel plaintext connection closed: {err}"
                        );
                    }
                });
                (client, task)
            }
            (TlsClientPlan::Enabled { client_config, .. }, None) => {
                cfg.ssl_mode(SslMode::Require);
                let tls = MakeRustlsConnect::new((**client_config).clone());
                let (client, connection) =
                    tokio::time::timeout(Duration::from_secs(10), cfg.connect(tls))
                        .await
                        .map_err(|_| connect_timeout_err())?
                        .map_err(|err| {
                            map_pg_error(&err, ExecutionPhase::Connect, KnownEffect::None)
                        })?;
                let task = tokio::spawn(async move {
                    if let Err(err) = connection.await {
                        tracing::debug!(
                            phase = "connection_task",
                            "PG TLS connection closed: {err}"
                        );
                    }
                });
                (client, task)
            }
            (TlsClientPlan::Enabled { client_config, .. }, Some(lease)) => {
                // Explicitly bind TLS domain to original remote `params.host` for VerifyFull SNI/SAN over SSH tunnel.
                cfg.ssl_mode(SslMode::Require);
                let mut make_tls = MakeRustlsConnect::new((**client_config).clone());
                let tls =
                    tokio_postgres::tls::MakeTlsConnect::<tokio::net::TcpStream>::make_tls_connect(
                        &mut make_tls,
                        &params.host,
                    )
                    .map_err(|err| {
                        EngineError::new(
                            ErrorCategory::Auth,
                            ExecutionPhase::Connect,
                            KnownEffect::None,
                            false,
                            format!("Invalid TLS target hostname '{}': {err}", params.host),
                            "Check target hostname or switch TLS policy.",
                        )
                    })?;
                let stream = tokio::time::timeout(
                    Duration::from_secs(10),
                    tokio::net::TcpStream::connect((
                        lease.endpoint().local_host.as_str(),
                        lease.endpoint().local_port,
                    )),
                )
                .await
                .map_err(|_| connect_timeout_err())?
                .map_err(|err| {
                    EngineError::new(
                        ErrorCategory::Network,
                        ExecutionPhase::Connect,
                        KnownEffect::None,
                        true,
                        format!("无法连接到本地 SSH 隧道端点: {err}"),
                        "请检查 SSH 隧道状态后重试。",
                    )
                })?;
                let (client, connection) =
                    tokio::time::timeout(Duration::from_secs(10), cfg.connect_raw(stream, tls))
                        .await
                        .map_err(|_| connect_timeout_err())?
                        .map_err(|err| {
                            map_pg_error(&err, ExecutionPhase::Connect, KnownEffect::None)
                        })?;
                let task = tokio::spawn(async move {
                    if let Err(err) = connection.await {
                        tracing::debug!(
                            phase = "connection_task",
                            "PG SSH-tunnel TLS connection closed: {err}"
                        );
                    }
                });
                (client, task)
            }
        };

        // Single-roundtrip handshake probe across PostgreSQL 10–18+; falls back cleanly on
        // PG-wire derivatives (e.g. older Redshift) that lack `server_version_num`.
        let (
            backend_pid,
            session_tz,
            current_search_path,
            current_database,
            short_server_version,
            parsed_version,
            account_context,
            mut server_read_only_enforced,
        ) = match client
            .query_one(
                "SELECT pg_backend_pid(),
                        current_setting('TimeZone'),
                        current_setting('search_path'),
                        current_database(),
                        current_setting('server_version'),
                        current_setting('server_version_num')::int,
                        version(),
                        current_user,
                        current_setting('default_transaction_read_only')",
                &[],
            )
            .await
        {
            Ok(row) => {
                let pid: i32 = row.get(0);
                let tz: String = row.get(1);
                let sp: String = row.get(2);
                let db: String = row.get(3);
                let short_ver: String = row.get(4);
                let ver_num_i32: i32 = row.get(5);
                let ver_num = u32::try_from(ver_num_i32).ok();
                let banner: String = row.get(6);
                let cur_user: String = row.get(7);
                let ro_setting: String = row.get(8);
                let parsed = parse_postgres_server_version(ver_num, &banner, Some(&short_ver));
                let acct = if cur_user.trim().is_empty() {
                    format!("{}@{}:{}", params.user, params.host, params.port)
                } else {
                    cur_user
                };
                (
                    pid,
                    tz,
                    sp,
                    db,
                    short_ver,
                    parsed,
                    acct,
                    ro_setting.eq_ignore_ascii_case("on"),
                )
            }
            Err(_) => {
                // Derivative/legacy fallback query using only standard `version()` & `current_database()`.
                let fb_row = client
                    .query_one("SELECT version(), current_database()", &[])
                    .await
                    .map_err(|err| {
                        map_pg_error(&err, ExecutionPhase::Connect, KnownEffect::None)
                    })?;
                let banner: String = fb_row.get(0);
                let db: String = fb_row.get(1);
                let parsed = parse_postgres_server_version(None, &banner, None);
                let short_ver = parsed
                    .as_ref()
                    .map(ServerVersion::short_version)
                    .unwrap_or_else(|| banner.clone());
                let acct = format!("{}@{}:{}", params.user, params.host, params.port);
                (
                    0,
                    "UTC".to_owned(),
                    "public".to_owned(),
                    db,
                    short_ver,
                    parsed,
                    acct,
                    false,
                )
            }
        };

        let (support_tier, features, _) =
            probe_support_tier_and_features(engine_kind, parsed_version.as_ref());
        let server_flavor = parsed_version
            .as_ref()
            .map(|v| v.flavor.clone())
            .unwrap_or_else(|| ServerFlavor::Unknown(short_server_version.clone()));

        if params.safety_profile == SafetyProfile::ReadOnlyGuard
            && purpose != SessionPurpose::Control
        {
            let ro_stmt = if engine_kind == EngineKind::CockroachDb
                || server_flavor == ServerFlavor::CockroachDb
            {
                "SET default_transaction_read_only = on"
            } else {
                "SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY"
            };
            client
                .batch_execute(ro_stmt)
                .await
                .map_err(|err| map_pg_error(&err, ExecutionPhase::Connect, KnownEffect::None))?;
            let ro_row = client
                .query_one("SHOW default_transaction_read_only", &[])
                .await
                .map_err(|err| map_pg_error(&err, ExecutionPhase::Connect, KnownEffect::None))?;
            let ro_val: String = ro_row.get(0);
            if ro_val != "on" {
                return Err(EngineError::new(
                    ErrorCategory::Permission,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    false,
                    format!(
                        "ReadOnlyGuard verification failed: default_transaction_read_only='{ro_val}'"
                    ),
                    "Aborting connection to avoid unprotected writes.",
                ));
            }
            server_read_only_enforced = true;
        }

        let capability_matrix = CapabilityMatrix::derive_from_probe(
            engine_kind,
            short_server_version.clone(),
            parsed_version.clone(),
            account_context.clone(),
            params.safety_profile,
            server_read_only_enforced,
            Vec::new(),
        );

        tracing::info!(
            phase = "connect",
            session_gen = session_gen.0,
            pg_backend_pid = backend_pid,
            support_tier = ?support_tier,
            "PostgreSQL session established"
        );

        Ok(Self {
            client,
            conn_task,
            engine_kind,
            backend_pid,
            short_server_version,
            parsed_version,
            server_flavor,
            support_tier,
            features,
            capability_matrix,
            account_context,
            current_database,
            current_search_path: Some(current_search_path),
            session_gen,
            purpose,
            session_tz,
            tls_plan,
            safety_profile: params.safety_profile,
            tx_state: TransactionState::AutoCommit,
            protocol_dirty: false,
            remote_host: params.host,
            _tunnel_lease: tunnel_lease,
        })
    }

    #[must_use]
    pub const fn backend_pid(&self) -> i32 {
        self.backend_pid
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

    #[must_use]
    pub const fn transaction_state(&self) -> TransactionState {
        self.tx_state
    }

    #[must_use]
    pub fn cancel_handle(&self) -> PostgresCancelHandle {
        let tunnel_endpoint = self
            ._tunnel_lease
            .as_ref()
            .map(|l| (l.endpoint().local_host.clone(), l.endpoint().local_port));
        PostgresCancelHandle {
            token: self.client.cancel_token(),
            tls_plan: self.tls_plan.clone(),
            remote_host: self.remote_host.clone(),
            tunnel_endpoint,
            session_gen: self.session_gen,
            backend_pid: self.backend_pid,
        }
    }

    /// Queries `pg_stat_ssl` for this backend to confirm whether TLS is active on the wire.
    pub async fn is_ssl_active(&self) -> Result<(bool, String), EngineError> {
        let row = self
            .client
            .query_one(
                "SELECT ssl, COALESCE(cipher, '') FROM pg_stat_ssl WHERE pid = pg_backend_pid()",
                &[],
            )
            .await
            .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
        Ok((row.get(0), row.get(1)))
    }

    /// Executes a single SQL statement over PostgreSQL's Extended Query protocol (`prepare` + `query_raw`)
    /// so binary wire formats, unknown OIDs, and streaming row backpressure work uniformly.
    pub async fn query_extended(&mut self, sql: &str) -> Result<PostgresResultSet, EngineError> {
        let stmt = match self.client.prepare(sql).await {
            Ok(s) => s,
            Err(err) => {
                let mapped = map_pg_error(&err, ExecutionPhase::Prepare, KnownEffect::None);
                self.update_tx_state_on_error(&mapped);
                return Err(mapped);
            }
        };

        let columns = columns_to_meta(stmt.columns());
        let empty_params: [&(dyn ToSql + Sync); 0] = [];
        let row_stream = match self.client.query_raw(&stmt, empty_params).await {
            Ok(s) => s,
            Err(err) => {
                let mapped = map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::Unknown);
                self.update_tx_state_on_error(&mapped);
                return Err(mapped);
            }
        };

        futures_util::pin_mut!(row_stream);
        let mut rows = Vec::new();
        while let Some(item) = row_stream.try_next().await.transpose() {
            match item {
                Ok(raw_row) => rows.push(decode_row(&raw_row, &self.session_tz)),
                Err(err) => {
                    let mapped = map_pg_error(&err, ExecutionPhase::Stream, KnownEffect::Unknown);
                    self.update_tx_state_on_error(&mapped);
                    return Err(mapped);
                }
            }
        }

        self.update_tx_state_on_success(sql);

        Ok(PostgresResultSet { columns, rows })
    }

    /// Requests cancellation of another backend via `pg_cancel_backend(pid)` (or `CANCEL <pid>` on Redshift).
    pub async fn pg_cancel_backend(&self, target_pid: i32) -> Result<bool, EngineError> {
        if self.engine_kind == EngineKind::Redshift
            || self.server_flavor == ServerFlavor::AmazonRedshift
        {
            let sql = crate::adapter::redshift_cancel_sql(target_pid);
            self.client
                .batch_execute(&sql)
                .await
                .map_err(|err| map_pg_error(&err, ExecutionPhase::Cancel, KnownEffect::Unknown))?;
            return Ok(true);
        }
        let row = self
            .client
            .query_one("SELECT pg_cancel_backend($1)", &[&target_pid])
            .await
            .map_err(|err| map_pg_error(&err, ExecutionPhase::Cancel, KnownEffect::Unknown))?;
        Ok(row.get(0))
    }

    pub async fn close(self) {
        drop(self.client);
        let _ = self.conn_task.await;
    }

    fn update_tx_state_on_success(&mut self, sql: &str) {
        let upper = sql.trim_start().to_ascii_uppercase();
        if upper.starts_with("BEGIN") || upper.starts_with("START TRANSACTION") {
            self.tx_state = TransactionState::InTransaction;
        } else if upper.starts_with("COMMIT")
            || upper.starts_with("END")
            || (upper.starts_with("ROLLBACK") && !upper.contains("TO SAVEPOINT"))
        {
            self.tx_state = TransactionState::AutoCommit;
        } else if upper.starts_with("ROLLBACK TO SAVEPOINT")
            && self.tx_state == TransactionState::InTransactionAborted
        {
            self.tx_state = TransactionState::InTransaction;
        }
    }

    fn update_tx_state_on_error(&mut self, err: &EngineError) {
        if err.sqlstate.as_deref() == Some("25P02")
            || self.tx_state == TransactionState::InTransaction
        {
            self.tx_state = TransactionState::InTransactionAborted;
        }
    }
}

impl DriverSession for PostgresSession {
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
        format!("postgres:{}", self.backend_pid)
    }

    fn transaction_state(&self) -> TransactionState {
        self.tx_state
    }

    fn current_database(&self) -> Option<String> {
        Some(self.current_database.clone())
    }

    fn current_search_path(&self) -> Option<String> {
        self.current_search_path.clone()
    }

    fn cancel_handle(&self) -> Arc<dyn DriverCancelHandle> {
        Arc::new(self.cancel_handle()) as Arc<dyn DriverCancelHandle>
    }

    fn cached_capability_matrix(&self) -> Option<CapabilityMatrix> {
        Some(self.capability_matrix.clone())
    }

    fn inspect_capabilities<'a>(
        &'a mut self,
    ) -> BoxFuture<'a, Result<CapabilityMatrix, EngineError>> {
        Box::pin(async move {
            let matrix = crate::metadata::inspect_capabilities(
                &self.client,
                self.engine_kind,
                self.safety_profile,
                &self.short_server_version,
                self.parsed_version.as_ref(),
                &self.account_context,
            )
            .await?;
            self.capability_matrix = matrix.clone();
            Ok(matrix)
        })
    }

    fn list_databases<'a>(&'a mut self) -> BoxFuture<'a, Result<Vec<DatabaseEntry>, EngineError>> {
        Box::pin(async move { crate::metadata::list_databases(&self.client).await })
    }

    fn list_schemas<'a>(
        &'a mut self,
        _database: &'a str,
    ) -> BoxFuture<'a, Result<Vec<SchemaNamespaceEntry>, EngineError>> {
        Box::pin(async move { crate::metadata::list_schemas(&self.client).await })
    }

    fn list_objects<'a>(
        &'a mut self,
        connection_id: &'a ConnectionId,
        config_revision: u64,
        database: &'a str,
        schema: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Vec<ObjectSummary>, EngineError>> {
        Box::pin(async move {
            let schema_name = schema.unwrap_or("public");
            crate::metadata::list_objects(
                &self.client,
                connection_id,
                config_revision,
                &self.account_context,
                database,
                schema_name,
                &self.server_flavor,
            )
            .await
        })
    }

    fn describe_table_keys<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableKeyInfo, EngineError>> {
        Box::pin(async move {
            crate::metadata::describe_table_keys(&self.client, target, &self.server_flavor).await
        })
    }

    fn describe_table_edit_capability<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableEditCapability, EngineError>> {
        Box::pin(async move {
            crate::metadata::describe_table_edit_capability(
                &self.client,
                target,
                self.safety_profile,
                &self.features,
                &self.server_flavor,
                self.support_tier,
            )
            .await
        })
    }

    fn table_exists<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<bool, EngineError>> {
        Box::pin(async move { crate::schema::table_exists(&self.client, target).await })
    }

    fn capture_table_schema_snapshot<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableSchemaSnapshot, EngineError>> {
        Box::pin(async move {
            crate::schema::capture_table_schema_snapshot(
                &self.client,
                target,
                &self.short_server_version,
                &self.features,
                &self.server_flavor,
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
                &self.client,
                endpoint,
                display,
                scope,
                &self.short_server_version,
                &self.features,
            )
            .await
        })
    }

    fn execute_ddl_step<'a>(&'a mut self, sql: &'a str) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async move { crate::schema::execute_ddl_step(&self.client, sql).await })
    }

    fn browse_table<'a>(
        &'a mut self,
        spec: &'a BrowseSpec,
        key_info: &'a TableKeyInfo,
        preview_threshold: usize,
    ) -> BoxFuture<'a, Result<BrowsePageResult, EngineError>> {
        Box::pin(async move {
            crate::metadata::browse_table(
                &self.client,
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
            crate::metadata::execute_statements_multi(
                &self.client,
                &self.session_tz,
                statements,
                row_cap,
                preview_threshold,
                &mut self.tx_state,
                &mut self.protocol_dirty,
                &self.current_database,
                &mut self.current_search_path,
            )
            .await
        })
    }

    fn commit_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<TransactionState, EngineError>> {
        Box::pin(async move {
            self.client.batch_execute("COMMIT").await.map_err(|err| {
                let mapped = map_pg_error(&err, ExecutionPhase::Commit, KnownEffect::Unknown);
                crate::metadata::update_pg_tx_state_on_error(&mut self.tx_state, &mapped);
                mapped
            })?;
            self.tx_state = TransactionState::AutoCommit;
            Ok(self.tx_state)
        })
    }

    fn rollback_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<TransactionState, EngineError>> {
        Box::pin(async move {
            self.client
                .batch_execute("ROLLBACK")
                .await
                .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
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

            let stmt = match self.client.prepare(sql).await {
                Ok(s) => s,
                Err(err) => {
                    let mapped = map_pg_error(&err, ExecutionPhase::Prepare, KnownEffect::None);
                    self.update_tx_state_on_error(&mapped);
                    if mapped.category == ErrorCategory::Network {
                        self.protocol_dirty = true;
                    }
                    return Err(mapped);
                }
            };

            let cols = columns_to_meta(stmt.columns());
            let empty_params: [&(dyn ToSql + Sync); 0] = [];
            let row_stream = match self.client.query_raw(&stmt, empty_params).await {
                Ok(s) => s,
                Err(err) => {
                    let mapped = map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None);
                    self.update_tx_state_on_error(&mapped);
                    if mapped.category == ErrorCategory::Network {
                        self.protocol_dirty = true;
                    }
                    return Err(mapped);
                }
            };

            let mut batch_seq: u64 = 0;
            let mut total_rows: u64 = 0;
            let mut truncated = false;
            let mut cancelled = false;
            let mut pending_rows: Vec<TypedRow> = Vec::with_capacity(row_cap.min(64));
            let mut pending_bytes: usize = 0;
            let mut stop_early = false;

            {
                futures_util::pin_mut!(row_stream);
                while let Some(item) = row_stream.try_next().await.transpose() {
                    let raw_row = match item {
                        Ok(r) => r,
                        Err(err) => {
                            let mapped =
                                map_pg_error(&err, ExecutionPhase::Stream, KnownEffect::Partial);
                            self.update_tx_state_on_error(&mapped);
                            if mapped.category == ErrorCategory::Network {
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
                        &self.session_tz,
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

            if stop_early {
                // Verify the connection drained cleanly within bounded time; otherwise mark dirty so runtime rebuilds.
                let probe = tokio::time::timeout(
                    Duration::from_millis(400),
                    self.client.query_one("SELECT 1::int4", &[]),
                )
                .await;
                if !matches!(probe, Ok(Ok(_))) {
                    self.protocol_dirty = true;
                }
            } else {
                self.update_tx_state_on_success(sql);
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
            let schema_name = row_id.target.schema.as_deref().unwrap_or("public");
            validate_sql_identifier(schema_name, "schema")?;
            validate_sql_identifier(&row_id.target.object_name, "table")?;
            validate_sql_identifier(column_name, "column")?;

            let mut where_clauses = Vec::with_capacity(row_id.pk_values.len());
            let mut owned_params: Vec<PgParamValue> = Vec::with_capacity(row_id.pk_values.len());
            for (idx, pk) in row_id.pk_values.iter().enumerate() {
                validate_sql_identifier(&pk.column_name, "primary key column")?;
                let param_index = idx + 1;
                let (cast_suffix, param) = typed_value_to_pg_param(&pk.value)?;
                where_clauses.push(format!(
                    "{} = ${param_index}{cast_suffix}",
                    quote_pg_ident(&pk.column_name)
                ));
                owned_params.push(param);
            }

            let sql = format!(
                "SELECT {} FROM {}.{} WHERE {} LIMIT 1",
                quote_pg_ident(column_name),
                quote_pg_ident(schema_name),
                quote_pg_ident(&row_id.target.object_name),
                where_clauses.join(" AND ")
            );

            let param_refs: Vec<&(dyn ToSql + Sync)> =
                owned_params.iter().map(PgParamValue::as_to_sql).collect();

            let row = self
                .client
                .query_opt(&sql, &param_refs)
                .await
                .map_err(|err| map_pg_error(&err, ExecutionPhase::Readback, KnownEffect::None))?;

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
            crate::apply::begin_apply_tx(&self.client).await?;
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
                &self.client,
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
                &self.client,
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
            crate::apply::execute_row_update(&self.client, target, row_identity, changed_cells)
                .await
        })
    }

    fn execute_row_delete<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        row_identity: &'a RowIdentity,
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        Box::pin(async move {
            crate::apply::execute_row_delete(&self.client, target, row_identity).await
        })
    }

    fn execute_row_insert<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        cells: &'a [NamedTypedValue],
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        Box::pin(async move { crate::apply::execute_row_insert(&self.client, target, cells).await })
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
                &self.client,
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
            let res = crate::apply::commit_apply_tx(&self.client).await;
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
            let res = crate::apply::rollback_apply_tx(&self.client).await;
            self.tx_state = TransactionState::AutoCommit;
            res
        })
    }

    fn probe_reusable<'a>(&'a mut self) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            if self.protocol_dirty || self.client.is_closed() {
                return false;
            }
            match tokio::time::timeout(
                Duration::from_secs(2),
                self.client.query_one("SELECT 1::int4", &[]),
            )
            .await
            {
                Ok(Ok(row)) => row.get::<_, i32>(0) == 1,
                _ => {
                    self.protocol_dirty = true;
                    false
                }
            }
        })
    }

    fn close(self: Box<Self>) -> BoxFuture<'static, Result<(), EngineError>> {
        Box::pin(async move {
            (*self).close().await;
            Ok(())
        })
    }
}

/// Protocol-level PostgreSQL cancel handle sending `(backend_pid, secret_key)` over the matching TLS policy
/// and SSH tunnel endpoint when connected through OpenSSH forwarding (`M4-02`).
#[derive(Clone)]
pub struct PostgresCancelHandle {
    token: CancelToken,
    tls_plan: TlsClientPlan,
    remote_host: String,
    tunnel_endpoint: Option<(String, u16)>,
    session_gen: SessionGeneration,
    backend_pid: i32,
}

impl PostgresCancelHandle {
    pub async fn cancel_query(&self) -> Result<(), EngineError> {
        if let Some((local_host, local_port)) = &self.tunnel_endpoint {
            let stream = tokio::time::timeout(
                Duration::from_secs(5),
                tokio::net::TcpStream::connect((local_host.as_str(), *local_port)),
            )
            .await
            .map_err(|_| connect_timeout_err())?
            .map_err(|err| {
                EngineError::new(
                    ErrorCategory::Network,
                    ExecutionPhase::Cancel,
                    KnownEffect::Unknown,
                    true,
                    format!("无法通过本地 SSH 隧道发送 PostgreSQL 取消请求: {err}"),
                    "请检查 SSH 隧道连通性后重试。",
                )
            })?;
            match &self.tls_plan {
                TlsClientPlan::Disabled => self.token.cancel_query_raw(stream, NoTls).await,
                TlsClientPlan::Enabled { client_config, .. } => {
                    let mut make_tls = MakeRustlsConnect::new((**client_config).clone());
                    let tls = tokio_postgres::tls::MakeTlsConnect::<tokio::net::TcpStream>::make_tls_connect(
                        &mut make_tls,
                        &self.remote_host,
                    )
                    .map_err(|err| {
                        EngineError::new(
                            ErrorCategory::Auth,
                            ExecutionPhase::Cancel,
                            KnownEffect::Unknown,
                            false,
                            format!("Invalid TLS target hostname '{}' for cancel: {err}", self.remote_host),
                            "Check target hostname or TLS policy.",
                        )
                    })?;
                    self.token.cancel_query_raw(stream, tls).await
                }
            }
            .map_err(|err| map_pg_error(&err, ExecutionPhase::Cancel, KnownEffect::Unknown))
        } else {
            match &self.tls_plan {
                TlsClientPlan::Disabled => self.token.cancel_query(NoTls).await,
                TlsClientPlan::Enabled { client_config, .. } => {
                    let tls = MakeRustlsConnect::new((**client_config).clone());
                    self.token.cancel_query(tls).await
                }
            }
            .map_err(|err| map_pg_error(&err, ExecutionPhase::Cancel, KnownEffect::Unknown))
        }
    }
}

impl DriverCancelHandle for PostgresCancelHandle {
    fn session_gen(&self) -> SessionGeneration {
        self.session_gen
    }

    fn backend_id(&self) -> String {
        format!("postgres:{}", self.backend_pid)
    }

    fn cancel_in_flight<'a>(&'a self) -> BoxFuture<'a, Result<CancelDispatchOutcome, EngineError>> {
        Box::pin(async move {
            self.cancel_query().await?;
            Ok(CancelDispatchOutcome::Dispatched)
        })
    }
}

pub(crate) enum PgParamValue {
    Int64(i64),
    Text(String),
    Bytes(Vec<u8>),
}

impl PgParamValue {
    pub(crate) fn as_to_sql(&self) -> &(dyn ToSql + Sync) {
        match self {
            Self::Int64(v) => v,
            Self::Text(v) => v,
            Self::Bytes(v) => v,
        }
    }
}

pub(crate) fn quote_pg_ident(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

pub(crate) fn typed_value_to_pg_param(
    val: &TypedValue,
) -> Result<(&'static str, PgParamValue), EngineError> {
    match val {
        TypedValue::Int64(v) => Ok(("", PgParamValue::Int64(*v))),
        TypedValue::UInt64(v) => {
            if let Ok(i) = i64::try_from(*v) {
                Ok(("", PgParamValue::Int64(i)))
            } else {
                Ok(("::text::numeric", PgParamValue::Text(v.to_string())))
            }
        }
        TypedValue::Decimal { raw, .. } => Ok(("::text::numeric", PgParamValue::Text(raw.clone()))),
        TypedValue::Text(s) => Ok(("", PgParamValue::Text(s.clone()))),
        TypedValue::EmptyString => Ok(("", PgParamValue::Text(String::new()))),
        TypedValue::Temporal { raw, .. } => Ok(("", PgParamValue::Text(raw.clone()))),
        TypedValue::Blob { bytes, .. } => Ok(("", PgParamValue::Bytes(bytes.clone()))),
        TypedValue::Unknown { raw_bytes, .. } => Ok(("", PgParamValue::Bytes(raw_bytes.clone()))),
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

fn connect_timeout_err() -> EngineError {
    EngineError::new(
        ErrorCategory::Network,
        ExecutionPhase::Connect,
        KnownEffect::None,
        true,
        "Timed out connecting to PostgreSQL server (10s).",
        "Verify host reachability, firewall rules, and port.",
    )
}

pub(crate) fn map_pg_error(
    err: &tokio_postgres::Error,
    phase: ExecutionPhase,
    known_effect: KnownEffect,
) -> EngineError {
    if let Some(db_err) = err.as_db_error() {
        return crate::adapter::classify_pg_sqlstate(
            db_err.code().code(),
            db_err.message(),
            phase,
            known_effect,
            err.to_string(),
        );
    }

    EngineError::new(
        ErrorCategory::Network,
        phase,
        known_effect,
        false,
        format!("PostgreSQL transport/TLS error: {err}"),
        "Verify host reachability, TLS policy, and server certificates.",
    )
}
