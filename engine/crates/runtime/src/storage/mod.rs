use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use tableray_domain::{
    ConnectionId, ConnectionProfile, Dialect, EngineError, EnvironmentTag, ErrorCategory,
    ExecutionPhase, KnownEffect, ProfileDraft, QueryHistoryEntry, SafetyProfile, SaveProfileResult,
    SshPolicy, TlsPolicy, VerificationItem, VerificationScope, VerificationSourceKind,
    VerificationStatus, WorkspaceLayoutRecord,
};

pub const CURRENT_SCHEMA_VERSION: u32 = 1;
const MIGRATION_V001_SQL: &str = include_str!("../../migrations/V001__init.sql");

type StorageJob = Box<dyn FnOnce(&mut Connection) + Send + 'static>;

/// Single-writer local SQLite store (`dev-landing.md §5.5`, `blueprint.md §10`).
///
/// All SQLite I/O runs serially on a dedicated OS thread with WAL mode, `0600` file permissions,
/// immutable versioned migrations, pre-upgrade atomic backup, and downgrade write-refusal.
pub struct LocalStore {
    db_path: PathBuf,
    tx: mpsc::Sender<StorageJob>,
}

impl std::fmt::Debug for LocalStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalStore")
            .field("db_path", &self.db_path)
            .finish()
    }
}

impl LocalStore {
    pub fn open(data_dir: &Path) -> Result<Self, EngineError> {
        let db_path = data_dir.join("tableray.db");
        let mut conn = open_and_migrate_db(&db_path)?;
        enforce_0600(&db_path)?;

        let (tx, rx) = mpsc::channel::<StorageJob>();
        thread::Builder::new()
            .name("tableray-sqlite-writer".to_owned())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job(&mut conn);
                }
            })
            .map_err(|err| {
                storage_err(
                    ExecutionPhase::Connect,
                    format!("Failed to spawn local SQLite writer thread: {err}"),
                )
            })?;

        tracing::info!(
            phase = "storage_init",
            schema_version = CURRENT_SCHEMA_VERSION,
            "Local SQLite single-writer store initialized"
        );

        Ok(Self { db_path, tx })
    }

    #[must_use]
    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// Runs a synchronous closure serially on the dedicated SQLite writer thread.
    pub fn exec_sync<T, F>(&self, op: F) -> Result<T, EngineError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, EngineError> + Send + 'static,
    {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx
            .send(Box::new(move |conn| {
                let res = op(conn);
                let _ = reply_tx.send(res);
            }))
            .map_err(|_| {
                storage_err(
                    ExecutionPhase::Execute,
                    "Local SQLite writer thread is closed.",
                )
            })?;

        reply_rx.recv().map_err(|_| {
            storage_err(
                ExecutionPhase::Execute,
                "Local SQLite writer dropped reply channel.",
            )
        })?
    }

    /// Runs an async-friendly closure on the dedicated SQLite writer thread without blocking Tokio workers.
    pub async fn exec_async<T, F>(&self, op: F) -> Result<T, EngineError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, EngineError> + Send + 'static,
    {
        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        self.tx
            .send(Box::new(move |conn| {
                let res = op(conn);
                let _ = reply_tx.send(res);
            }))
            .map_err(|_| {
                storage_err(
                    ExecutionPhase::Execute,
                    "Local SQLite writer thread is closed.",
                )
            })?;

        reply_rx.await.map_err(|_| {
            storage_err(
                ExecutionPhase::Execute,
                "Local SQLite writer dropped async reply channel.",
            )
        })?
    }

    // --- Connection Profiles ---

    pub fn list_profiles(&self) -> Result<Vec<ConnectionProfile>, EngineError> {
        self.exec_sync(list_profiles_inner)
    }

    pub fn get_profile(
        &self,
        connection_id: &str,
    ) -> Result<Option<ConnectionProfile>, EngineError> {
        let id = connection_id.to_owned();
        self.exec_sync(move |conn| get_profile_inner(conn, &id))
    }

    pub fn save_profile(&self, draft: ProfileDraft) -> Result<SaveProfileResult, EngineError> {
        self.exec_sync(move |conn| save_profile_inner(conn, draft))
    }

    pub fn delete_profile(&self, connection_id: &str) -> Result<bool, EngineError> {
        let id = connection_id.to_owned();
        self.exec_sync(move |conn| {
            let affected = conn
                .execute(
                    "DELETE FROM connection_profiles WHERE connection_id = ?1",
                    params![id],
                )
                .map_err(|err| {
                    storage_err(
                        ExecutionPhase::Execute,
                        format!("Failed to delete connection profile: {err}"),
                    )
                })?;
            Ok(affected > 0)
        })
    }

    // --- Workspace Layouts ---

    pub fn load_workspace_layout(
        &self,
        connection_id: &str,
    ) -> Result<Option<WorkspaceLayoutRecord>, EngineError> {
        let id = connection_id.to_owned();
        self.exec_sync(move |conn| {
            conn.query_row(
                "SELECT workspace_id, connection_id, open_documents_json, table_view_prefs_json, panel_geometry_json, updated_at
                 FROM workspace_layouts WHERE connection_id = ?1",
                params![id],
                |row| {
                    Ok(WorkspaceLayoutRecord {
                        workspace_id: row.get(0)?,
                        connection_id: ConnectionId(row.get(1)?),
                        open_documents_json: row.get(2)?,
                        table_view_prefs_json: row.get(3)?,
                        panel_geometry_json: row.get(4)?,
                        updated_at: row.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(|err| {
                storage_err(
                    ExecutionPhase::Readback,
                    format!("Failed to load workspace layout: {err}"),
                )
            })
        })
    }

    pub fn save_workspace_layout(
        &self,
        connection_id: ConnectionId,
        open_documents_json: String,
        table_view_prefs_json: String,
        panel_geometry_json: String,
    ) -> Result<WorkspaceLayoutRecord, EngineError> {
        self.exec_sync(move |conn| {
            let now = utc_rfc3339_now();
            let existing_id: Option<String> = conn
                .query_row(
                    "SELECT workspace_id FROM workspace_layouts WHERE connection_id = ?1",
                    params![connection_id.0],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|err| {
                    storage_err(
                        ExecutionPhase::Execute,
                        format!("Failed to query workspace layout: {err}"),
                    )
                })?;
            let workspace_id =
                existing_id.unwrap_or_else(|| format!("ws_{}", ulid::Ulid::new()));
            conn.execute(
                "INSERT INTO workspace_layouts (workspace_id, connection_id, open_documents_json, table_view_prefs_json, panel_geometry_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(connection_id) DO UPDATE SET
                   open_documents_json = excluded.open_documents_json,
                   table_view_prefs_json = excluded.table_view_prefs_json,
                   panel_geometry_json = excluded.panel_geometry_json,
                   updated_at = excluded.updated_at",
                params![
                    workspace_id,
                    connection_id.0,
                    open_documents_json,
                    table_view_prefs_json,
                    panel_geometry_json,
                    now
                ],
            )
            .map_err(|err| {
                storage_err(
                    ExecutionPhase::Execute,
                    format!("Failed to save workspace layout: {err}"),
                )
            })?;

            Ok(WorkspaceLayoutRecord {
                workspace_id,
                connection_id,
                open_documents_json,
                table_view_prefs_json,
                panel_geometry_json,
                updated_at: now,
            })
        })
    }

    // --- Query History (gated by SafetyProfile) ---

    pub fn record_query_history(
        &self,
        safety_profile: SafetyProfile,
        connection_id: ConnectionId,
        database_name: String,
        sql_text: String,
        execution_status: String,
        duration_ms: u64,
    ) -> Result<Option<QueryHistoryEntry>, EngineError> {
        // Protected and ReadOnlyGuard profiles MUST NOT persist query history by default (blueprint §4.1).
        if safety_profile != SafetyProfile::Standard {
            return Ok(None);
        }
        self.exec_sync(move |conn| {
            let history_id = format!("hist_{}", ulid::Ulid::new());
            let executed_at = utc_rfc3339_now();
            conn.execute(
                "INSERT INTO query_history (history_id, connection_id, database_name, sql_text, execution_status, duration_ms, executed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    history_id,
                    connection_id.0,
                    database_name,
                    sql_text,
                    execution_status,
                    duration_ms as i64,
                    executed_at
                ],
            )
            .map_err(|err| {
                storage_err(
                    ExecutionPhase::Execute,
                    format!("Failed to persist query history: {err}"),
                )
            })?;
            Ok(Some(QueryHistoryEntry {
                history_id,
                connection_id,
                database_name,
                sql_text,
                execution_status,
                duration_ms,
                executed_at,
            }))
        })
    }

    pub fn list_query_history(
        &self,
        connection_id: Option<String>,
        limit: u32,
    ) -> Result<Vec<QueryHistoryEntry>, EngineError> {
        let cap = i64::from(limit.clamp(1, 500));
        self.exec_sync(move |conn| {
            let mut entries = Vec::new();
            if let Some(conn_id) = connection_id {
                let mut stmt = conn
                    .prepare(
                        "SELECT history_id, connection_id, database_name, sql_text, execution_status, duration_ms, executed_at
                         FROM query_history WHERE connection_id = ?1 ORDER BY executed_at DESC LIMIT ?2",
                    )
                    .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
                let rows = stmt
                    .query_map(params![conn_id, cap], map_history_row)
                    .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
                for row in rows {
                    entries.push(row.map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?);
                }
            } else {
                let mut stmt = conn
                    .prepare(
                        "SELECT history_id, connection_id, database_name, sql_text, execution_status, duration_ms, executed_at
                         FROM query_history ORDER BY executed_at DESC LIMIT ?1",
                    )
                    .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
                let rows = stmt
                    .query_map(params![cap], map_history_row)
                    .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
                for row in rows {
                    entries.push(row.map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?);
                }
            }
            Ok(entries)
        })
    }

    // --- Verification Items (ADR-0002) ---

    pub fn create_verification_item(
        &self,
        source_kind: VerificationSourceKind,
        source_ref_id: String,
        scope: VerificationScope,
        expected_summary_json: String,
    ) -> Result<VerificationItem, EngineError> {
        self.exec_sync(move |conn| {
            let verification_id = format!("verif_{}", ulid::Ulid::new());
            let created_at = utc_rfc3339_now();
            let source_str = match source_kind {
                VerificationSourceKind::TaskJob => "task_job",
                VerificationSourceKind::QueryRun => "query_run",
            };
            let scope_kind_str = match &scope {
                VerificationScope::Object { .. } => "object",
                VerificationScope::Database { .. } => "database",
            };
            let scope_target_json = serde_json::to_string(&scope)
                .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;

            conn.execute(
                "INSERT INTO verification_items (verification_id, source_kind, source_ref_id, scope_kind, scope_target_json, expected_summary_json, status, resolution_note, created_at, resolved_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'open', NULL, ?7, NULL)",
                params![
                    verification_id,
                    source_str,
                    source_ref_id,
                    scope_kind_str,
                    scope_target_json,
                    expected_summary_json,
                    created_at
                ],
            )
            .map_err(|err| {
                storage_err(
                    ExecutionPhase::Execute,
                    format!("Failed to persist verification item: {err}"),
                )
            })?;

            tracing::warn!(
                phase = "verification_created",
                verification_id = %verification_id,
                scope_kind = scope_kind_str,
                "Persisted open VerificationItem"
            );

            Ok(VerificationItem {
                verification_id,
                source_kind,
                source_ref_id,
                scope,
                expected_summary_json,
                status: VerificationStatus::Open,
                resolution_note: None,
                created_at,
                resolved_at: None,
            })
        })
    }

    pub fn list_open_verifications(&self) -> Result<Vec<VerificationItem>, EngineError> {
        self.exec_sync(|conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT verification_id, source_kind, source_ref_id, scope_target_json, expected_summary_json, status, resolution_note, created_at, resolved_at
                     FROM verification_items WHERE status = 'open' ORDER BY created_at DESC",
                )
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let rows = stmt
                .query_map([], map_verification_row)
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row.map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?);
            }
            Ok(items)
        })
    }

    pub fn clear_verification_manually(
        &self,
        verification_id: &str,
        reason: &str,
    ) -> Result<VerificationItem, EngineError> {
        let trimmed = reason.trim().to_owned();
        if trimmed.is_empty() {
            return Err(EngineError::new(
                ErrorCategory::Constraint,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "手动消警待核实项必须填写核验说明原因。",
                "请填写已核验说明后再确认消警。",
            ));
        }
        let id = verification_id.to_owned();
        self.exec_sync(move |conn| {
            let resolved_at = utc_rfc3339_now();
            let updated = conn
                .execute(
                    "UPDATE verification_items
                     SET status = 'manually_cleared', resolution_note = ?2, resolved_at = ?3
                     WHERE verification_id = ?1 AND status = 'open'",
                    params![id, trimmed, resolved_at],
                )
                .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            if updated == 0 {
                return Err(EngineError::new(
                    ErrorCategory::Conflict,
                    ExecutionPhase::Execute,
                    KnownEffect::None,
                    false,
                    format!("待核实项 {id} 不存在或已消警。"),
                    "请刷新待核实列表。",
                ));
            }
            conn.query_row(
                "SELECT verification_id, source_kind, source_ref_id, scope_target_json, expected_summary_json, status, resolution_note, created_at, resolved_at
                 FROM verification_items WHERE verification_id = ?1",
                params![id],
                map_verification_row,
            )
            .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))
        })
    }
}

fn open_and_migrate_db(db_path: &Path) -> Result<Connection, EngineError> {
    let mut conn = Connection::open(db_path).map_err(|err| {
        storage_err(
            ExecutionPhase::Connect,
            format!("Failed to open local SQLite database: {err}"),
        )
    })?;

    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;",
    )
    .map_err(|err| {
        storage_err(
            ExecutionPhase::Connect,
            format!("Failed to configure SQLite PRAGMAs: {err}"),
        )
    })?;

    let db_version: u32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|err| {
            storage_err(
                ExecutionPhase::Connect,
                format!("Failed to read SQLite user_version: {err}"),
            )
        })?;

    if db_version > CURRENT_SCHEMA_VERSION {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            format!(
                "本地数据格式版本（v{db_version}）高于当前 TableRay 支持版本（v{CURRENT_SCHEMA_VERSION}），已拒绝写入以防数据损坏。"
            ),
            "请升级至新版 TableRay 后再打开该数据目录。",
        ));
    }

    if db_version < CURRENT_SCHEMA_VERSION {
        let backup_uri = if db_version > 0 && db_path.exists() {
            Some(backup_database_file(db_path, db_version)?)
        } else {
            None
        };

        let tx = conn.transaction().map_err(|err| {
            storage_err(
                ExecutionPhase::Connect,
                format!("Failed to begin SQLite migration transaction: {err}"),
            )
        })?;

        if db_version < 1 {
            tx.execute_batch(MIGRATION_V001_SQL).map_err(|err| {
                storage_err(
                    ExecutionPhase::Connect,
                    format!("Failed to apply V001__init.sql: {err}"),
                )
            })?;
            let checksum = sha256_hex(MIGRATION_V001_SQL.as_bytes());
            tx.execute(
                "INSERT OR REPLACE INTO format_migrations (schema_version, applied_at, backup_uri, checksum)
                 VALUES (?1, ?2, ?3, ?4)",
                params![1_i64, utc_rfc3339_now(), backup_uri, checksum],
            )
            .map_err(|err| {
                storage_err(
                    ExecutionPhase::Connect,
                    format!("Failed to record V001 migration metadata: {err}"),
                )
            })?;
            tx.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION)
                .map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to update PRAGMA user_version: {err}"),
                    )
                })?;
        }

        tx.commit().map_err(|err| {
            storage_err(
                ExecutionPhase::Connect,
                format!("Failed to commit SQLite migration transaction: {err}"),
            )
        })?;
    }

    Ok(conn)
}

fn backup_database_file(db_path: &Path, old_version: u32) -> Result<String, EngineError> {
    let ts = utc_compact_timestamp();
    let backup_name = format!("tableray.db.bak-v{old_version}-{ts}");
    let backup_path = db_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(&backup_name);
    fs::copy(db_path, &backup_path).map_err(|err| {
        storage_err(
            ExecutionPhase::Connect,
            format!("Failed to create pre-upgrade backup '{backup_name}': {err}"),
        )
    })?;
    enforce_0600(&backup_path)?;
    if let Ok(file) = fs::File::open(&backup_path) {
        let _ = file.sync_all();
    }
    Ok(backup_path.display().to_string())
}

fn enforce_0600(path: &Path) -> Result<(), EngineError> {
    #[cfg(unix)]
    if path.exists() {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|err| {
            storage_err(
                ExecutionPhase::Connect,
                format!("Failed to set 0600 permissions on local storage file: {err}"),
            )
        })?;
    }
    Ok(())
}

fn list_profiles_inner(conn: &mut Connection) -> Result<Vec<ConnectionProfile>, EngineError> {
    let mut stmt = conn
        .prepare(
            "SELECT connection_id, name, group_name, environment_tag_json, safety_profile, dialect,
                    host, port, username, default_database, timezone_policy, tls_policy_json,
                    ssh_policy_json, credential_ref, config_revision, updated_at
             FROM connection_profiles
             ORDER BY group_name ASC, name ASC",
        )
        .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
    let rows = stmt
        .query_map([], map_profile_row)
        .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
    let mut profiles = Vec::new();
    for row in rows {
        profiles.push(row.map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?);
    }
    Ok(profiles)
}

fn get_profile_inner(
    conn: &mut Connection,
    connection_id: &str,
) -> Result<Option<ConnectionProfile>, EngineError> {
    conn.query_row(
        "SELECT connection_id, name, group_name, environment_tag_json, safety_profile, dialect,
                host, port, username, default_database, timezone_policy, tls_policy_json,
                ssh_policy_json, credential_ref, config_revision, updated_at
         FROM connection_profiles WHERE connection_id = ?1",
        params![connection_id],
        map_profile_row,
    )
    .optional()
    .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))
}

fn save_profile_inner(
    conn: &mut Connection,
    draft: ProfileDraft,
) -> Result<SaveProfileResult, EngineError> {
    if draft.name.trim().is_empty()
        || draft.host.trim().is_empty()
        || draft.username.trim().is_empty()
    {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "连接名称、主机地址与用户名均不能为空。",
            "请填写完整的连接信息后再保存。",
        ));
    }

    let now = utc_rfc3339_now();
    let existing = match &draft.connection_id {
        Some(id) => get_profile_inner(conn, &id.0)?,
        None => None,
    };

    let (connection_id, config_revision, revision_incremented) = match existing {
        Some(prev) => {
            let changed = prev.identity_or_security_changed(&draft);
            let rev = if changed {
                prev.config_revision.saturating_add(1)
            } else {
                prev.config_revision
            };
            (prev.connection_id, rev, changed)
        }
        None => {
            let id = draft
                .connection_id
                .clone()
                .unwrap_or_else(ConnectionId::generate);
            (id, 1, true)
        }
    };

    let env_json = serde_json::to_string(&draft.environment_tag)
        .map_err(|e| storage_err(ExecutionPhase::Prepare, e.to_string()))?;
    let tls_json = serde_json::to_string(&draft.tls_policy)
        .map_err(|e| storage_err(ExecutionPhase::Prepare, e.to_string()))?;
    let ssh_json = serde_json::to_string(&draft.ssh_policy)
        .map_err(|e| storage_err(ExecutionPhase::Prepare, e.to_string()))?;
    let safety_str = safety_to_str(draft.safety_profile);
    let dialect_str = dialect_to_str(draft.dialect);

    conn.execute(
        "INSERT INTO connection_profiles (
            connection_id, name, group_name, environment_tag_json, safety_profile, dialect,
            host, port, username, default_database, timezone_policy, tls_policy_json,
            ssh_policy_json, credential_ref, config_revision, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
         ON CONFLICT(connection_id) DO UPDATE SET
            name = excluded.name,
            group_name = excluded.group_name,
            environment_tag_json = excluded.environment_tag_json,
            safety_profile = excluded.safety_profile,
            dialect = excluded.dialect,
            host = excluded.host,
            port = excluded.port,
            username = excluded.username,
            default_database = excluded.default_database,
            timezone_policy = excluded.timezone_policy,
            tls_policy_json = excluded.tls_policy_json,
            ssh_policy_json = excluded.ssh_policy_json,
            credential_ref = excluded.credential_ref,
            config_revision = excluded.config_revision,
            updated_at = excluded.updated_at",
        params![
            connection_id.0,
            draft.name,
            draft.group_name,
            env_json,
            safety_str,
            dialect_str,
            draft.host,
            i64::from(draft.port),
            draft.username,
            draft.default_database,
            draft.timezone_policy,
            tls_json,
            ssh_json,
            draft.credential_ref,
            config_revision as i64,
            now
        ],
    )
    .map_err(|err| {
        storage_err(
            ExecutionPhase::Execute,
            format!("Failed to save connection profile: {err}"),
        )
    })?;

    Ok(SaveProfileResult {
        profile: ConnectionProfile {
            connection_id,
            name: draft.name,
            group_name: draft.group_name,
            environment_tag: draft.environment_tag,
            safety_profile: draft.safety_profile,
            dialect: draft.dialect,
            host: draft.host,
            port: draft.port,
            username: draft.username,
            default_database: draft.default_database,
            timezone_policy: draft.timezone_policy,
            tls_policy: draft.tls_policy,
            ssh_policy: draft.ssh_policy,
            credential_ref: draft.credential_ref,
            config_revision,
            updated_at: now,
        },
        revision_incremented,
    })
}

fn map_profile_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ConnectionProfile> {
    let env_json: String = row.get(3)?;
    let safety_str: String = row.get(4)?;
    let dialect_str: String = row.get(5)?;
    let tls_json: String = row.get(11)?;
    let ssh_json: String = row.get(12)?;

    let environment_tag: EnvironmentTag =
        serde_json::from_str(&env_json).unwrap_or_else(|_| EnvironmentTag::dev());
    let tls_policy: TlsPolicy = serde_json::from_str(&tls_json).unwrap_or(TlsPolicy::Disabled);
    let ssh_policy: SshPolicy = serde_json::from_str(&ssh_json).unwrap_or_default();

    Ok(ConnectionProfile {
        connection_id: ConnectionId(row.get(0)?),
        name: row.get(1)?,
        group_name: row.get(2)?,
        environment_tag,
        safety_profile: str_to_safety(&safety_str),
        dialect: str_to_dialect(&dialect_str),
        host: row.get(6)?,
        port: row.get::<_, i64>(7)? as u16,
        username: row.get(8)?,
        default_database: row.get(9)?,
        timezone_policy: row.get(10)?,
        tls_policy,
        ssh_policy,
        credential_ref: row.get(13)?,
        config_revision: row.get::<_, i64>(14)? as u64,
        updated_at: row.get(15)?,
    })
}

fn map_history_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<QueryHistoryEntry> {
    Ok(QueryHistoryEntry {
        history_id: row.get(0)?,
        connection_id: ConnectionId(row.get(1)?),
        database_name: row.get(2)?,
        sql_text: row.get(3)?,
        execution_status: row.get(4)?,
        duration_ms: row.get::<_, i64>(5)? as u64,
        executed_at: row.get(6)?,
    })
}

fn map_verification_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<VerificationItem> {
    let source_str: String = row.get(1)?;
    let scope_json: String = row.get(3)?;
    let status_str: String = row.get(5)?;

    let source_kind = match source_str.as_str() {
        "task_job" => VerificationSourceKind::TaskJob,
        _ => VerificationSourceKind::QueryRun,
    };
    let scope: VerificationScope =
        serde_json::from_str(&scope_json).unwrap_or_else(|_| VerificationScope::Database {
            connection_id: ConnectionId("conn_unknown".to_owned()),
            database: String::new(),
        });
    let status = match status_str.as_str() {
        "verified_by_readback" => VerificationStatus::VerifiedByReadback,
        "manually_cleared" => VerificationStatus::ManuallyCleared,
        _ => VerificationStatus::Open,
    };

    Ok(VerificationItem {
        verification_id: row.get(0)?,
        source_kind,
        source_ref_id: row.get(2)?,
        scope,
        expected_summary_json: row.get(4)?,
        status,
        resolution_note: row.get(6)?,
        created_at: row.get(7)?,
        resolved_at: row.get(8)?,
    })
}

fn safety_to_str(s: SafetyProfile) -> &'static str {
    match s {
        SafetyProfile::Standard => "standard",
        SafetyProfile::Protected => "protected",
        SafetyProfile::ReadOnlyGuard => "read_only_guard",
    }
}

fn str_to_safety(s: &str) -> SafetyProfile {
    match s {
        "protected" => SafetyProfile::Protected,
        "read_only_guard" => SafetyProfile::ReadOnlyGuard,
        _ => SafetyProfile::Standard,
    }
}

fn dialect_to_str(d: Dialect) -> &'static str {
    match d {
        Dialect::MySql84 => "mysql84",
        Dialect::Postgres17 => "postgres17",
    }
}

fn str_to_dialect(s: &str) -> Dialect {
    match s {
        "postgres17" => Dialect::Postgres17,
        _ => Dialect::MySql84,
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Formats current UTC time as ISO-8601 / RFC 3339 (`YYYY-MM-DDTHH:MM:SSZ`) without extra date crates.
#[must_use]
pub fn utc_rfc3339_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_unix_secs_rfc3339(secs)
}

fn utc_compact_timestamp() -> String {
    utc_rfc3339_now().replace([':', '-'], "")
}

/// Howard Hinnant's exact civil-from-days proleptic Gregorian algorithm.
#[must_use]
pub fn format_unix_secs_rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn storage_err(phase: ExecutionPhase, detail: impl Into<String>) -> EngineError {
    EngineError::new(
        ErrorCategory::Internal,
        phase,
        KnownEffect::None,
        false,
        detail,
        "检查本地数据目录权限与磁盘空间后重试。",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initializes_all_nine_tables_wal_and_0600_mode() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LocalStore::open(dir.path()).expect("open store");

        let table_count: i64 = store
            .exec_sync(|conn| {
                let count: i64 = conn
                    .query_row(
                        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
                        [],
                        |row| row.get(0),
                    )
                    .expect("count tables");
                Ok(count)
            })
            .expect("query tables");
        assert_eq!(table_count, 9);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(store.db_path())
                .expect("db metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn refuses_write_when_db_version_exceeds_supported_schema_version() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("tableray.db");
        {
            let conn = Connection::open(&db_path).expect("open raw");
            conn.pragma_update(None, "user_version", 99_u32)
                .expect("set future version");
        }
        let err = LocalStore::open(dir.path()).expect_err("must refuse future schema version");
        assert_eq!(err.category, ErrorCategory::Protocol);
        assert!(err.ui_detail.contains("v99"));
    }

    #[test]
    fn profile_revision_and_safety_gated_history_and_verification_roundtrip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LocalStore::open(dir.path()).expect("open store");

        let saved = store
            .save_profile(ProfileDraft {
                connection_id: None,
                name: "Dev MySQL".to_owned(),
                group_name: "Local".to_owned(),
                environment_tag: EnvironmentTag::dev(),
                safety_profile: SafetyProfile::Standard,
                dialect: Dialect::MySql84,
                host: "127.0.0.1".to_owned(),
                port: 13306,
                username: "tableray_ro".to_owned(),
                default_database: Some("sales_dev".to_owned()),
                timezone_policy: None,
                tls_policy: TlsPolicy::Disabled,
                ssh_policy: SshPolicy::None,
                credential_ref: Some("cred_1".to_owned()),
            })
            .expect("create profile");
        assert_eq!(saved.profile.config_revision, 1);
        assert!(saved.revision_incremented);

        // Display-only update must NOT bump config_revision.
        let renamed = store
            .save_profile(ProfileDraft {
                connection_id: Some(saved.profile.connection_id.clone()),
                name: "Dev MySQL Renamed".to_owned(),
                group_name: "Core".to_owned(),
                environment_tag: EnvironmentTag::test(),
                safety_profile: saved.profile.safety_profile,
                dialect: saved.profile.dialect,
                host: saved.profile.host.clone(),
                port: saved.profile.port,
                username: saved.profile.username.clone(),
                default_database: saved.profile.default_database.clone(),
                timezone_policy: saved.profile.timezone_policy.clone(),
                tls_policy: saved.profile.tls_policy.clone(),
                ssh_policy: saved.profile.ssh_policy.clone(),
                credential_ref: saved.profile.credential_ref.clone(),
            })
            .expect("rename profile");
        assert_eq!(renamed.profile.config_revision, 1);
        assert!(!renamed.revision_incremented);

        // Security field change MUST bump config_revision.
        let hardened = store
            .save_profile(ProfileDraft {
                connection_id: Some(saved.profile.connection_id.clone()),
                name: renamed.profile.name.clone(),
                group_name: renamed.profile.group_name.clone(),
                environment_tag: renamed.profile.environment_tag.clone(),
                safety_profile: SafetyProfile::Protected,
                dialect: renamed.profile.dialect,
                host: renamed.profile.host.clone(),
                port: renamed.profile.port,
                username: renamed.profile.username.clone(),
                default_database: renamed.profile.default_database.clone(),
                timezone_policy: renamed.profile.timezone_policy.clone(),
                tls_policy: renamed.profile.tls_policy.clone(),
                ssh_policy: renamed.profile.ssh_policy.clone(),
                credential_ref: renamed.profile.credential_ref.clone(),
            })
            .expect("harden profile");
        assert_eq!(hardened.profile.config_revision, 2);
        assert!(hardened.revision_incremented);

        // Protected & ReadOnlyGuard MUST NOT persist query history.
        let skipped = store
            .record_query_history(
                SafetyProfile::Protected,
                saved.profile.connection_id.clone(),
                "sales_dev".to_owned(),
                "SELECT 1".to_owned(),
                "completed".to_owned(),
                12,
            )
            .expect("record protected");
        assert!(skipped.is_none());

        let kept = store
            .record_query_history(
                SafetyProfile::Standard,
                saved.profile.connection_id.clone(),
                "sales_dev".to_owned(),
                "SELECT 2".to_owned(),
                "completed".to_owned(),
                15,
            )
            .expect("record standard");
        assert!(kept.is_some());
        assert_eq!(
            store
                .list_query_history(None, 20)
                .expect("list history")
                .len(),
            1
        );

        // Database-scoped VerificationItem lifecycle
        let verif = store
            .create_verification_item(
                VerificationSourceKind::QueryRun,
                "run_42".to_owned(),
                VerificationScope::Database {
                    connection_id: saved.profile.connection_id.clone(),
                    database: "sales_dev".to_owned(),
                },
                "{\"sql_preview\":\"UPDATE orders ...\"}".to_owned(),
            )
            .expect("create verif");
        assert_eq!(store.list_open_verifications().expect("open").len(), 1);
        let cleared = store
            .clear_verification_manually(&verif.verification_id, "已通过只读查询确认未写入")
            .expect("clear verif");
        assert_eq!(cleared.status, VerificationStatus::ManuallyCleared);
        assert!(
            store
                .list_open_verifications()
                .expect("open after clear")
                .is_empty()
        );
    }

    #[test]
    fn formats_known_utc_rfc3339_timestamps_accurately() {
        assert_eq!(format_unix_secs_rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(
            format_unix_secs_rfc3339(1_709_164_800),
            "2024-02-29T00:00:00Z"
        );
    }
}
