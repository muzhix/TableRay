use std::time::Duration;

use futures_util::TryStreamExt;
use tableray_domain::{
    ColumnMeta, EngineError, EphemeralCredential, ErrorCategory, ExecutionPhase, KnownEffect,
    SafetyProfile, SessionGeneration, TlsPolicy, TransactionState, TypedRow,
};
use tableray_transport::{TlsClientPlan, build_tls_client_plan, validate_tls_policy_for_host};
use tokio::task::JoinHandle;
use tokio_postgres::config::SslMode;
use tokio_postgres::{CancelToken, Client, Config, NoTls};
use tokio_postgres_rustls::MakeRustlsConnect;

use crate::decode::{columns_to_meta, decode_row};

/// Connection parameters for a single physical PostgreSQL 17 session.
#[derive(Debug, Clone)]
pub struct PostgresConnectParams {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: EphemeralCredential,
    pub database: String,
    pub tls_policy: TlsPolicy,
    pub safety_profile: SafetyProfile,
}

/// Captured Extended Query result set from PostgreSQL 17.
#[derive(Debug, Clone)]
pub struct PostgresResultSet {
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<TypedRow>,
}

/// Isolated physical PostgreSQL 17 session bound to `SessionGeneration`, `pg_backend_pid()`,
/// native protocol `CancelToken`, and four-state `TransactionState`.
pub struct PostgresSession {
    client: Client,
    conn_task: JoinHandle<()>,
    backend_pid: i32,
    session_gen: SessionGeneration,
    session_tz: String,
    tls_plan: TlsClientPlan,
    safety_profile: SafetyProfile,
    tx_state: TransactionState,
}

impl PostgresSession {
    pub async fn connect(
        params: PostgresConnectParams,
        session_gen: SessionGeneration,
    ) -> Result<Self, EngineError> {
        validate_tls_policy_for_host(&params.tls_policy, &params.host)?;
        let tls_plan = build_tls_client_plan(&params.tls_policy)?;

        let mut cfg = Config::new();
        cfg.host(&params.host)
            .port(params.port)
            .user(&params.user)
            .password(params.password.expose_secret())
            .dbname(&params.database)
            .connect_timeout(Duration::from_secs(10));

        // Explicit drop zeroizes ephemeral credential memory immediately after Config is populated.
        drop(params.password);

        let (client, conn_task) = match &tls_plan {
            TlsClientPlan::Disabled => {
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
            TlsClientPlan::Enabled { client_config, .. } => {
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
        };

        let meta_row = client
            .query_one("SELECT pg_backend_pid(), current_setting('TimeZone')", &[])
            .await
            .map_err(|err| map_pg_error(&err, ExecutionPhase::Connect, KnownEffect::None))?;
        let backend_pid: i32 = meta_row.get(0);
        let session_tz: String = meta_row.get(1);

        if params.safety_profile == SafetyProfile::ReadOnlyGuard {
            client
                .batch_execute("SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY")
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
        }

        tracing::info!(
            phase = "connect",
            session_gen = session_gen.0,
            pg_backend_pid = backend_pid,
            "PostgreSQL 17 session established"
        );

        Ok(Self {
            client,
            conn_task,
            backend_pid,
            session_gen,
            session_tz,
            tls_plan,
            safety_profile: params.safety_profile,
            tx_state: TransactionState::AutoCommit,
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
        PostgresCancelHandle {
            token: self.client.cancel_token(),
            tls_plan: self.tls_plan.clone(),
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
        let empty_params: [&(dyn tokio_postgres::types::ToSql + Sync); 0] = [];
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

    /// Requests cancellation of another backend via `pg_cancel_backend(pid)` from a dedicated `Control` session.
    pub async fn pg_cancel_backend(&self, target_pid: i32) -> Result<bool, EngineError> {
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
        if err.sqlstate.as_deref() == Some("25P02") {
            self.tx_state = TransactionState::InTransactionAborted;
        } else if self.tx_state == TransactionState::InTransaction {
            self.tx_state = TransactionState::InTransactionAborted;
        }
    }
}

/// Protocol-level PostgreSQL cancel handle sending `(backend_pid, secret_key)` over the matching TLS policy.
#[derive(Clone)]
pub struct PostgresCancelHandle {
    token: CancelToken,
    tls_plan: TlsClientPlan,
}

impl PostgresCancelHandle {
    pub async fn cancel_query(&self) -> Result<(), EngineError> {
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

fn map_pg_error(
    err: &tokio_postgres::Error,
    phase: ExecutionPhase,
    known_effect: KnownEffect,
) -> EngineError {
    if let Some(db_err) = err.as_db_error() {
        let code = db_err.code().code().to_owned();
        let category = match code.as_str() {
            "28P01" | "28000" => ErrorCategory::Auth,
            "42501" | "25006" => ErrorCategory::Permission,
            "42601" => ErrorCategory::Syntax,
            c if c.starts_with("23") => ErrorCategory::Constraint,
            "57014" => ErrorCategory::Cancelled,
            _ => ErrorCategory::Protocol,
        };
        return EngineError::new(
            category,
            phase,
            known_effect,
            false,
            format!("PostgreSQL error ({code}): {}", db_err.message()),
            "Inspect the PostgreSQL SQLSTATE and statement context.",
        )
        .with_server_meta(None, Some(code), err.to_string());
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
