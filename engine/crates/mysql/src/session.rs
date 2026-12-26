use std::time::Duration;

use mysql_async::prelude::*;
use mysql_async::{Conn, OptsBuilder, Row, SslOpts};
use tableray_domain::{
    ColumnMeta, EngineError, EphemeralCredential, ErrorCategory, ExecutionPhase, KnownEffect,
    SafetyProfile, SessionGeneration, TlsPolicy, TypedRow,
};
use tableray_transport::{TlsClientPlan, build_tls_client_plan, validate_tls_policy_for_host};

use crate::decode::{columns_to_meta, decode_row};

/// Connection parameters for a single physical MySQL 8.4 session.
#[derive(Debug, Clone)]
pub struct MySqlConnectParams {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: EphemeralCredential,
    pub database: Option<String>,
    pub tls_policy: TlsPolicy,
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

/// Isolated physical MySQL 8.4 session bound to a `SessionGeneration` and server `CONNECTION_ID()`.
pub struct MySqlSession {
    conn: Conn,
    connection_id: u64,
    session_gen: SessionGeneration,
    session_tz: String,
    safety_profile: SafetyProfile,
}

impl MySqlSession {
    pub async fn connect(
        params: MySqlConnectParams,
        session_gen: SessionGeneration,
    ) -> Result<Self, EngineError> {
        validate_tls_policy_for_host(&params.tls_policy, &params.host)?;
        let tls_plan = build_tls_client_plan(&params.tls_policy)?;

        let mut opts = OptsBuilder::default()
            .ip_or_hostname(params.host.clone())
            .tcp_port(params.port)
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
                // Under VerifyCa, we cryptographically validate the CA chain with tableray-transport's
                // shared rustls ClientConfig and pass the verified leaf SAN via tls_hostname_override,
                // keeping accept_invalid_certs=false on the actual MySQL session too.
                let mut ssl = SslOpts::default().with_danger_accept_invalid_certs(!verify_ca);

                if verify_ca && !verify_hostname {
                    let verified_san = tableray_transport::verify_mysql_starttls_and_extract_san(
                        &params.host,
                        params.port,
                        client_config,
                    )
                    .await?;
                    if let Some(san) = verified_san {
                        ssl = ssl.with_danger_tls_hostname_override(Some(san));
                    } else {
                        ssl = ssl.with_danger_skip_domain_validation(true);
                    }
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

        // Explicit drop ensures ephemeral credential memory is zeroized as soon as OptsBuilder is built.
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

        let (connection_id, session_tz): (u64, String) = conn
            .query_first("SELECT CONNECTION_ID(), @@SESSION.time_zone")
            .await
            .map_err(|err| map_mysql_error(&err, ExecutionPhase::Connect, KnownEffect::None))?
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    false,
                    "Failed to query MySQL CONNECTION_ID() and session time_zone.",
                    "Retry establishing the connection.",
                )
            })?;

        if params.safety_profile == SafetyProfile::ReadOnlyGuard {
            conn.query_drop("SET SESSION transaction_read_only = ON")
                .await
                .map_err(|err| map_mysql_error(&err, ExecutionPhase::Connect, KnownEffect::None))?;
            let ro_flag: Option<u8> = conn
                .query_first("SELECT @@SESSION.transaction_read_only")
                .await
                .map_err(|err| map_mysql_error(&err, ExecutionPhase::Connect, KnownEffect::None))?;
            if ro_flag != Some(1) {
                return Err(EngineError::new(
                    ErrorCategory::Permission,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    false,
                    "ReadOnlyGuard verification failed: MySQL session did not activate transaction_read_only=ON.",
                    "Aborting connection to avoid unprotected writes.",
                ));
            }
        }

        tracing::info!(
            phase = "connect",
            session_gen = session_gen.0,
            mysql_pid = connection_id,
            "MySQL 8.4 session established"
        );

        Ok(Self {
            conn,
            connection_id,
            session_gen,
            session_tz,
            safety_profile: params.safety_profile,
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
        use futures_util::StreamExt;

        let mut result_sets = Vec::new();
        let mut query_result =
            self.conn.query_iter(sql).await.map_err(|err| {
                map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::Unknown)
            })?;

        let session_tz = self.session_tz.clone();
        let mut partial_err: Option<EngineError> = None;

        while !query_result.is_empty() {
            let cols = columns_to_meta(&query_result.columns_ref());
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

        if partial_err.is_none() {
            if let Err(err) = query_result.drop_result().await {
                partial_err = Some(map_mysql_error(
                    &err,
                    ExecutionPhase::Stream,
                    KnownEffect::Partial,
                ));
            }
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

fn map_mysql_error(
    err: &mysql_async::Error,
    phase: ExecutionPhase,
    known_effect: KnownEffect,
) -> EngineError {
    match err {
        mysql_async::Error::Server(srv) => {
            let category = match srv.code {
                1045 | 1698 | 2061 => ErrorCategory::Auth,
                1044 | 1142 | 1143 | 1227 | 1792 => ErrorCategory::Permission,
                1064 => ErrorCategory::Syntax,
                1062 | 1451 | 1452 => ErrorCategory::Constraint,
                1317 | 1969 => ErrorCategory::Cancelled,
                _ => ErrorCategory::Protocol,
            };
            EngineError::new(
                category,
                phase,
                known_effect,
                false,
                format!("MySQL error {} ({}): {}", srv.code, srv.state, srv.message),
                "Inspect the MySQL error code and verify permissions or statement syntax.",
            )
            .with_server_meta(
                Some(u32::from(srv.code)),
                Some(srv.state.clone()),
                err.to_string(),
            )
        }
        mysql_async::Error::Io(_) | mysql_async::Error::Other(_) => EngineError::new(
            ErrorCategory::Network,
            phase,
            known_effect,
            false,
            format!("MySQL transport/TLS error: {err}"),
            "Verify host reachability, TLS policy, and server certificates.",
        ),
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
