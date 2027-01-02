mod m3;
mod m5;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use sha2::{Digest, Sha256};
use tableray_domain::{
    ConnectionEndpoint, ConnectionId, ConnectionProfile, EngineError, EngineKind, EnvironmentTag,
    ErrorCategory, ExecutionPhase, KnownEffect, ProfileDraft, QueryHistoryEntry, QueryHistoryPage,
    RecentSqlFileEntry, SafetyProfile, SaveProfileResult, SavedQueryDraft, SavedQueryEntry,
    VerificationItem, VerificationScope, VerificationSourceKind, VerificationStatus,
    WorkspaceLayoutRecord,
};

pub const CURRENT_SCHEMA_VERSION: u32 = 7;
pub(super) const MIGRATION_V001_SQL: &str = include_str!("../../migrations/V001__init.sql");
pub(super) const MIGRATION_V002_SQL: &str =
    include_str!("../../migrations/V002__sidebar_queries_and_history_enrichment.sql");
const MIGRATION_V003_SQL: &str =
    include_str!("../../migrations/V003__m3_plan_and_receipt_indexes.sql");
const MIGRATION_V004_SQL: &str =
    include_str!("../../migrations/V004__m4_import_resume_metadata.sql");
const MIGRATION_V005_SQL: &str =
    include_str!("../../migrations/V005__m5_schema_compare_indexes.sql");
const MIGRATION_V006_SQL: &str = include_str!("../../migrations/V006__multi_engine_dialect.sql");
const MIGRATION_V007_SQL: &str =
    include_str!("../../migrations/V007__polymorphic_connection_endpoint.sql");
const MAX_HISTORY_ROWS_PER_CONNECTION: i64 = 1000;
const DEFAULT_MAX_RECENT_SQL_FILES: i64 = 10;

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

    #[allow(clippy::too_many_arguments)]
    pub fn record_query_history(
        &self,
        safety_profile: SafetyProfile,
        connection_id: ConnectionId,
        database_name: String,
        schema_name: Option<String>,
        sql_text: String,
        execution_status: String,
        duration_ms: u64,
        row_count: Option<u64>,
        error_summary: Option<String>,
        verification_id: Option<String>,
    ) -> Result<Option<QueryHistoryEntry>, EngineError> {
        // Protected and ReadOnlyGuard profiles MUST NOT persist query history by default (blueprint §4.1).
        if safety_profile != SafetyProfile::Standard {
            return Ok(None);
        }
        self.exec_sync(move |conn| {
            let history_id = format!("hist_{}", ulid::Ulid::new());
            let executed_at = utc_rfc3339_now();
            conn.execute(
                "INSERT INTO query_history (
                    history_id, connection_id, database_name, schema_name, sql_text,
                    execution_status, duration_ms, row_count, error_summary, verification_id, executed_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    history_id,
                    connection_id.0,
                    database_name,
                    schema_name,
                    sql_text,
                    execution_status,
                    duration_ms as i64,
                    row_count.map(|v| v as i64),
                    error_summary,
                    verification_id,
                    executed_at
                ],
            )
            .map_err(|err| {
                storage_err(
                    ExecutionPhase::Execute,
                    format!("Failed to persist query history: {err}"),
                )
            })?;
            // Enforce per-connection retention cap so local SQLite never grows unbounded.
            let _ = conn.execute(
                "DELETE FROM query_history
                 WHERE connection_id = ?1
                   AND history_id NOT IN (
                       SELECT history_id FROM query_history
                       WHERE connection_id = ?1
                       ORDER BY executed_at DESC, history_id DESC
                       LIMIT ?2
                   )",
                params![connection_id.0, MAX_HISTORY_ROWS_PER_CONNECTION],
            );
            Ok(Some(QueryHistoryEntry {
                history_id,
                connection_id,
                database_name,
                schema_name,
                sql_text,
                execution_status,
                duration_ms,
                row_count,
                error_summary,
                verification_id,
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
                        "SELECT history_id, connection_id, database_name, schema_name, sql_text,
                                execution_status, duration_ms, row_count, error_summary, verification_id, executed_at
                         FROM query_history WHERE connection_id = ?1
                         ORDER BY executed_at DESC, history_id DESC LIMIT ?2",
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
                        "SELECT history_id, connection_id, database_name, schema_name, sql_text,
                                execution_status, duration_ms, row_count, error_summary, verification_id, executed_at
                         FROM query_history
                         ORDER BY executed_at DESC, history_id DESC LIMIT ?1",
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

    pub fn search_query_history(
        &self,
        connection_id: String,
        database_filter: Option<String>,
        status_filter: Option<String>,
        search_text: Option<String>,
        limit: u32,
        offset: u32,
    ) -> Result<QueryHistoryPage, EngineError> {
        let cap = i64::from(limit.clamp(1, 500));
        let off = i64::from(offset);
        self.exec_sync(move |conn| {
            let db_filter = database_filter
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            let status_key = status_filter
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty() && s != "all");
            let pattern = search_text
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .map(|s| format!("%{}%", escape_like(&s)));

            let mut where_clauses = vec!["connection_id = ?1".to_owned()];
            let mut sql_params: Vec<rusqlite::types::Value> =
                vec![rusqlite::types::Value::Text(connection_id)];

            if let Some(db) = db_filter {
                sql_params.push(rusqlite::types::Value::Text(db));
                where_clauses.push(format!("database_name = ?{}", sql_params.len()));
            }
            if let Some(st) = status_key {
                match st.as_str() {
                    "success" | "ok" | "completed" => {
                        where_clauses.push(
                            "(LOWER(execution_status) LIKE '%ok%' OR LOWER(execution_status) LIKE '%success%' OR LOWER(execution_status) = 'completed')"
                                .to_owned(),
                        );
                    }
                    "failed" | "error" => {
                        where_clauses.push(
                            "(LOWER(execution_status) LIKE '%fail%' OR LOWER(execution_status) LIKE '%err%' OR LOWER(execution_status) LIKE '%cancel%')"
                                .to_owned(),
                        );
                    }
                    "unknown" | "verification" => {
                        where_clauses.push(
                            "(LOWER(execution_status) LIKE '%unknown%' OR LOWER(execution_status) LIKE '%disconnect%' OR verification_id IS NOT NULL)"
                                .to_owned(),
                        );
                    }
                    _ => {}
                }
            }
            if let Some(pat) = pattern {
                sql_params.push(rusqlite::types::Value::Text(pat));
                let idx = sql_params.len();
                where_clauses.push(format!(
                    "(LOWER(sql_text) LIKE ?{idx} ESCAPE '\\' OR LOWER(database_name) LIKE ?{idx} ESCAPE '\\')"
                ));
            }

            let where_sql = where_clauses.join(" AND ");
            let count_sql = format!("SELECT COUNT(*) FROM query_history WHERE {where_sql}");
            let total_count: i64 = conn
                .query_row(&count_sql, rusqlite::params_from_iter(sql_params.iter()), |row| {
                    row.get(0)
                })
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;

            let mut list_params = sql_params;
            list_params.push(rusqlite::types::Value::Integer(cap));
            let limit_idx = list_params.len();
            list_params.push(rusqlite::types::Value::Integer(off));
            let offset_idx = list_params.len();

            let list_sql = format!(
                "SELECT history_id, connection_id, database_name, schema_name, sql_text,
                        execution_status, duration_ms, row_count, error_summary, verification_id, executed_at
                 FROM query_history
                 WHERE {where_sql}
                 ORDER BY executed_at DESC, history_id DESC
                 LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
            );
            let mut stmt = conn
                .prepare(&list_sql)
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(list_params.iter()), map_history_row)
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let mut entries = Vec::new();
            for row in rows {
                entries.push(row.map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?);
            }
            let total_u64 = total_count.max(0) as u64;
            let has_more = (off.max(0) as u64).saturating_add(entries.len() as u64) < total_u64;
            Ok(QueryHistoryPage {
                entries,
                total_count: total_u64,
                has_more,
            })
        })
    }

    pub fn delete_query_history_entry(&self, history_id: String) -> Result<(), EngineError> {
        self.exec_sync(move |conn| {
            conn.execute(
                "DELETE FROM query_history WHERE history_id = ?1",
                params![history_id],
            )
            .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            Ok(())
        })
    }

    pub fn clear_query_history(&self, connection_id: String) -> Result<u64, EngineError> {
        self.exec_sync(move |conn| {
            let deleted = conn
                .execute(
                    "DELETE FROM query_history WHERE connection_id = ?1",
                    params![connection_id],
                )
                .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            Ok(deleted as u64)
        })
    }

    // --- Persistent Saved Queries (V002) ---

    pub fn list_saved_queries(
        &self,
        connection_id: String,
        engine_kind: EngineKind,
        search_text: Option<String>,
        database_filter: Option<String>,
    ) -> Result<Vec<SavedQueryEntry>, EngineError> {
        let engine_kind_str = engine_kind.as_slug().to_owned();
        self.exec_sync(move |conn| {
            let db_filter = database_filter
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            let pattern = search_text
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .map(|s| format!("%{}%", escape_like(&s)));

            let mut where_clauses = vec![
                "(connection_id = ?1 OR (connection_id IS NULL AND (engine_kind = ?2 OR engine_kind = 'any')))"
                    .to_owned(),
            ];
            let mut sql_params: Vec<rusqlite::types::Value> = vec![
                rusqlite::types::Value::Text(connection_id),
                rusqlite::types::Value::Text(engine_kind_str),
            ];
            if let Some(db) = db_filter {
                sql_params.push(rusqlite::types::Value::Text(db));
                where_clauses.push(format!("database_name = ?{}", sql_params.len()));
            }
            if let Some(pat) = pattern {
                sql_params.push(rusqlite::types::Value::Text(pat));
                let idx = sql_params.len();
                where_clauses.push(format!(
                    "(LOWER(title) LIKE ?{idx} ESCAPE '\\' OR LOWER(sql_text) LIKE ?{idx} ESCAPE '\\' OR LOWER(COALESCE(database_name, '')) LIKE ?{idx} ESCAPE '\\')"
                ));
            }

            let sql = format!(
                "SELECT saved_query_id, connection_id, engine_kind, title, database_name, schema_name,
                        sql_text, folder_name, is_pinned, created_at, updated_at, last_opened_at
                 FROM saved_queries
                 WHERE {}
                 ORDER BY is_pinned DESC, updated_at DESC, saved_query_id DESC",
                where_clauses.join(" AND ")
            );
            let mut stmt = conn
                .prepare(&sql)
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let rows = stmt
                .query_map(
                    rusqlite::params_from_iter(sql_params.iter()),
                    extract_saved_query_raw,
                )
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let mut items = Vec::new();
            for row in rows {
                let raw = row.map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
                items.push(decode_saved_query_raw(raw)?);
            }
            Ok(items)
        })
    }

    pub fn upsert_saved_query(
        &self,
        draft: SavedQueryDraft,
    ) -> Result<SavedQueryEntry, EngineError> {
        let trimmed_title = draft.title.trim().to_owned();
        if trimmed_title.is_empty() {
            return Err(EngineError::new(
                ErrorCategory::Constraint,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "收藏标题不能为空。",
                "请输入收藏查询的名称后再保存。",
            ));
        }
        self.exec_sync(move |conn| {
            let now = utc_rfc3339_now();
            let engine_kind_str = match draft.engine_kind {
                Some(k) => k.as_slug(),
                None => "any",
            };
            let existing_created_and_opened: Option<(String, Option<String>)> = match &draft.saved_query_id {
                Some(id) => conn
                    .query_row(
                        "SELECT created_at, last_opened_at FROM saved_queries WHERE saved_query_id = ?1",
                        params![id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
                    .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?,
                None => None,
            };

            let saved_query_id = draft
                .saved_query_id
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("sq_{}", ulid::Ulid::new()));
            let (created_at, last_opened_at) = existing_created_and_opened
                .unwrap_or_else(|| (now.clone(), None));
            let conn_id_str = draft.connection_id.as_ref().map(|c| c.0.clone());
            let db_name = draft
                .database_name
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            let schema_name = draft
                .schema_name
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());

            conn.execute(
                "INSERT INTO saved_queries (
                    saved_query_id, connection_id, engine_kind, title, database_name, schema_name,
                    sql_text, folder_name, is_pinned, created_at, updated_at, last_opened_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(saved_query_id) DO UPDATE SET
                    connection_id = excluded.connection_id,
                    engine_kind = excluded.engine_kind,
                    title = excluded.title,
                    database_name = excluded.database_name,
                    schema_name = excluded.schema_name,
                    sql_text = excluded.sql_text,
                    folder_name = excluded.folder_name,
                    is_pinned = excluded.is_pinned,
                    updated_at = excluded.updated_at",
                params![
                    saved_query_id,
                    conn_id_str,
                    engine_kind_str,
                    trimmed_title,
                    db_name,
                    schema_name,
                    draft.sql_text,
                    draft.folder_name,
                    i64::from(draft.is_pinned),
                    created_at,
                    now,
                    last_opened_at
                ],
            )
            .map_err(|e| storage_err(ExecutionPhase::Execute, format!("Failed to save query: {e}")))?;

            Ok(SavedQueryEntry {
                saved_query_id,
                connection_id: draft.connection_id,
                engine_kind: draft.engine_kind,
                title: trimmed_title,
                database_name: db_name,
                schema_name,
                sql_text: draft.sql_text,
                folder_name: draft.folder_name,
                is_pinned: draft.is_pinned,
                created_at,
                updated_at: now,
                last_opened_at,
            })
        })
    }

    pub fn touch_saved_query_opened(&self, saved_query_id: String) -> Result<(), EngineError> {
        self.exec_sync(move |conn| {
            let now = utc_rfc3339_now();
            conn.execute(
                "UPDATE saved_queries SET last_opened_at = ?2 WHERE saved_query_id = ?1",
                params![saved_query_id, now],
            )
            .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            Ok(())
        })
    }

    pub fn delete_saved_query(&self, saved_query_id: String) -> Result<(), EngineError> {
        self.exec_sync(move |conn| {
            conn.execute(
                "DELETE FROM saved_queries WHERE saved_query_id = ?1",
                params![saved_query_id],
            )
            .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            Ok(())
        })
    }

    // --- Recent Local SQL Files (path references only, V002) ---

    pub fn list_recent_sql_files(
        &self,
        connection_id: String,
        limit: u32,
    ) -> Result<Vec<RecentSqlFileEntry>, EngineError> {
        let cap = i64::from(limit.clamp(1, 50));
        self.exec_sync(move |conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT recent_file_id, connection_id, file_path, display_name, last_opened_at
                     FROM recent_sql_files
                     WHERE connection_id = ?1
                     ORDER BY last_opened_at DESC, recent_file_id DESC
                     LIMIT ?2",
                )
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let rows = stmt
                .query_map(params![connection_id, cap], map_recent_sql_file_row)
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row.map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?);
            }
            Ok(items)
        })
    }

    pub fn record_recent_sql_file(
        &self,
        connection_id: ConnectionId,
        file_path: String,
        display_name: String,
    ) -> Result<RecentSqlFileEntry, EngineError> {
        self.exec_sync(move |conn| {
            let now = utc_rfc3339_now();
            let existing_id: Option<String> = conn
                .query_row(
                    "SELECT recent_file_id FROM recent_sql_files WHERE connection_id = ?1 AND file_path = ?2",
                    params![connection_id.0, file_path],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let recent_file_id = existing_id.unwrap_or_else(|| format!("rsql_{}", ulid::Ulid::new()));

            conn.execute(
                "INSERT INTO recent_sql_files (recent_file_id, connection_id, file_path, display_name, last_opened_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(connection_id, file_path) DO UPDATE SET
                    display_name = excluded.display_name,
                    last_opened_at = excluded.last_opened_at",
                params![recent_file_id, connection_id.0, file_path, display_name, now],
            )
            .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;

            // Keep only the latest N recent files per connection.
            let _ = conn.execute(
                "DELETE FROM recent_sql_files
                 WHERE connection_id = ?1
                   AND recent_file_id NOT IN (
                       SELECT recent_file_id FROM recent_sql_files
                       WHERE connection_id = ?1
                       ORDER BY last_opened_at DESC, recent_file_id DESC
                       LIMIT ?2
                   )",
                params![connection_id.0, DEFAULT_MAX_RECENT_SQL_FILES],
            );

            Ok(RecentSqlFileEntry {
                recent_file_id,
                connection_id,
                file_path,
                display_name,
                last_opened_at: now,
            })
        })
    }

    pub fn remove_recent_sql_file(&self, recent_file_id: String) -> Result<(), EngineError> {
        self.exec_sync(move |conn| {
            conn.execute(
                "DELETE FROM recent_sql_files WHERE recent_file_id = ?1",
                params![recent_file_id],
            )
            .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            Ok(())
        })
    }

    pub fn clear_recent_sql_files(&self, connection_id: String) -> Result<(), EngineError> {
        self.exec_sync(move |conn| {
            conn.execute(
                "DELETE FROM recent_sql_files WHERE connection_id = ?1",
                params![connection_id],
            )
            .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            Ok(())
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
    // M5-10: Before opening read-write or switching journal_mode=WAL, inspect PRAGMA user_version
    // on existing files strictly in READ_ONLY mode so higher-version databases experience zero
    // byte mutation and produce no `-wal`/`-shm` sidecar files (`plan-m5.md §3.6.2`).
    if db_path.exists() {
        let ro_conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|err| {
                storage_err(
                    ExecutionPhase::Connect,
                    format!("Failed to inspect local SQLite database in read-only mode: {err}"),
                )
            })?;
        let ro_version: u32 = ro_conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|err| {
                storage_err(
                    ExecutionPhase::Connect,
                    format!("Failed to read SQLite user_version: {err}"),
                )
            })?;
        drop(ro_conn);

        if ro_version > CURRENT_SCHEMA_VERSION {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!(
                    "本地数据格式版本（v{ro_version}）高于当前 TableRay 支持版本（v{CURRENT_SCHEMA_VERSION}），已拒绝写入以防数据损坏。"
                ),
                "请升级至新版 TableRay 后再打开该数据目录。",
            ));
        }
    }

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
            // Flush any uncheckpointed WAL pages into the main database file before copying backup (`E-09`).
            conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
                .map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to checkpoint SQLite WAL before upgrade backup: {err}"),
                    )
                })?;
            Some(backup_database_file(db_path, db_version)?)
        } else {
            None
        };

        // SQLite 12-step table rebuild rule (ADR-0014 / ADR-0015): PRAGMA foreign_keys = OFF MUST be
        // issued outside the transaction when applying V006 or V007 so rebuilding `connection_profiles`
        // never triggers `ON DELETE CASCADE` on `workspace_layouts`, `saved_queries`, or `recent_sql_files`.
        let needs_fk_off = db_version < 7;
        if needs_fk_off {
            conn.execute_batch("PRAGMA foreign_keys = OFF;")
                .map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!(
                            "Failed to disable SQLite foreign_keys prior to V006 rebuild: {err}"
                        ),
                    )
                })?;
        }

        let migration_res: Result<(), EngineError> = (|| {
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
            }

            if db_version < 2 {
                tx.execute_batch(MIGRATION_V002_SQL).map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!(
                            "Failed to apply V002__sidebar_queries_and_history_enrichment.sql: {err}"
                        ),
                    )
                })?;
                let checksum = sha256_hex(MIGRATION_V002_SQL.as_bytes());
                tx.execute(
                    "INSERT OR REPLACE INTO format_migrations (schema_version, applied_at, backup_uri, checksum)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![2_i64, utc_rfc3339_now(), backup_uri, checksum],
                )
                .map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to record V002 migration metadata: {err}"),
                    )
                })?;
            }

            if db_version < 3 {
                tx.execute_batch(MIGRATION_V003_SQL).map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to apply V003__m3_plan_and_receipt_indexes.sql: {err}"),
                    )
                })?;
                let checksum = sha256_hex(MIGRATION_V003_SQL.as_bytes());
                tx.execute(
                    "INSERT OR REPLACE INTO format_migrations (schema_version, applied_at, backup_uri, checksum)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![3_i64, utc_rfc3339_now(), backup_uri, checksum],
                )
                .map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to record V003 migration metadata: {err}"),
                    )
                })?;
            }

            if db_version < 4 {
                tx.execute_batch(MIGRATION_V004_SQL).map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to apply V004__m4_import_resume_metadata.sql: {err}"),
                    )
                })?;
                let checksum = sha256_hex(MIGRATION_V004_SQL.as_bytes());
                tx.execute(
                    "INSERT OR REPLACE INTO format_migrations (schema_version, applied_at, backup_uri, checksum)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![4_i64, utc_rfc3339_now(), backup_uri, checksum],
                )
                .map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to record V004 migration metadata: {err}"),
                    )
                })?;
            }

            if db_version < 5 {
                tx.execute_batch(MIGRATION_V005_SQL).map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to apply V005__m5_schema_compare_indexes.sql: {err}"),
                    )
                })?;
                let checksum = sha256_hex(MIGRATION_V005_SQL.as_bytes());
                tx.execute(
                    "INSERT OR REPLACE INTO format_migrations (schema_version, applied_at, backup_uri, checksum)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![5_i64, utc_rfc3339_now(), backup_uri, checksum],
                )
                .map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to record V005 migration metadata: {err}"),
                    )
                })?;
            }

            if db_version < 6 {
                tx.execute_batch(MIGRATION_V006_SQL).map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to apply V006__multi_engine_dialect.sql: {err}"),
                    )
                })?;
                let checksum = sha256_hex(MIGRATION_V006_SQL.as_bytes());
                tx.execute(
                    "INSERT OR REPLACE INTO format_migrations (schema_version, applied_at, backup_uri, checksum)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![6_i64, utc_rfc3339_now(), backup_uri, checksum],
                )
                .map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to record V006 migration metadata: {err}"),
                    )
                })?;

                // Assert zero foreign key violations inside the migration transaction before commit.
                let mut fk_stmt = tx.prepare("PRAGMA foreign_key_check;").map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to run PRAGMA foreign_key_check: {err}"),
                    )
                })?;
                let fk_violations: Vec<String> = fk_stmt
                    .query_map([], |row| {
                        let table: String = row.get(0)?;
                        let rowid: i64 = row.get(1)?;
                        let parent: String = row.get(2)?;
                        Ok(format!("{table}(rowid={rowid}) -> {parent}"))
                    })
                    .map_err(|err| {
                        storage_err(
                            ExecutionPhase::Connect,
                            format!("Failed to inspect foreign_key_check rows: {err}"),
                        )
                    })?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|err| {
                        storage_err(
                            ExecutionPhase::Connect,
                            format!("Failed to collect foreign_key_check rows: {err}"),
                        )
                    })?;
                drop(fk_stmt);
                if !fk_violations.is_empty() {
                    return Err(storage_err(
                        ExecutionPhase::Connect,
                        format!(
                            "SQLite V006 migration aborted due to foreign key violations: {}",
                            fk_violations.join(", ")
                        ),
                    ));
                }
            }

            if db_version < 7 {
                tx.execute_batch(MIGRATION_V007_SQL).map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to apply V007__polymorphic_connection_endpoint.sql: {err}"),
                    )
                })?;
                let checksum = sha256_hex(MIGRATION_V007_SQL.as_bytes());
                tx.execute(
                    "INSERT OR REPLACE INTO format_migrations (schema_version, applied_at, backup_uri, checksum)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![7_i64, utc_rfc3339_now(), backup_uri, checksum],
                )
                .map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to record V007 migration metadata: {err}"),
                    )
                })?;

                let mut fk_stmt = tx.prepare("PRAGMA foreign_key_check;").map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to run PRAGMA foreign_key_check after V007: {err}"),
                    )
                })?;
                let fk_violations: Vec<String> = fk_stmt
                    .query_map([], |row| {
                        let table: String = row.get(0)?;
                        let rowid: i64 = row.get(1)?;
                        let parent: String = row.get(2)?;
                        Ok(format!("{table}(rowid={rowid}) -> {parent}"))
                    })
                    .map_err(|err| {
                        storage_err(
                            ExecutionPhase::Connect,
                            format!("Failed to inspect V007 foreign_key_check rows: {err}"),
                        )
                    })?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|err| {
                        storage_err(
                            ExecutionPhase::Connect,
                            format!("Failed to collect V007 foreign_key_check rows: {err}"),
                        )
                    })?;
                drop(fk_stmt);
                if !fk_violations.is_empty() {
                    return Err(storage_err(
                        ExecutionPhase::Connect,
                        format!(
                            "SQLite V007 migration aborted due to foreign key violations: {}",
                            fk_violations.join(", ")
                        ),
                    ));
                }
            }

            tx.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION)
                .map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to update PRAGMA user_version: {err}"),
                    )
                })?;

            tx.commit().map_err(|err| {
                storage_err(
                    ExecutionPhase::Connect,
                    format!("Failed to commit SQLite migration transaction: {err}"),
                )
            })?;
            Ok(())
        })();

        // Unconditionally restore `PRAGMA foreign_keys = ON` regardless of commit/rollback outcome.
        if needs_fk_off {
            let restore_res = conn.execute_batch("PRAGMA foreign_keys = ON;");
            if migration_res.is_ok() {
                restore_res.map_err(|err| {
                    storage_err(
                        ExecutionPhase::Connect,
                        format!("Failed to restore SQLite foreign_keys = ON after V006: {err}"),
                    )
                })?;
            }
        }
        migration_res?;
    }

    m3::recover_orphaned_running_write_tasks(&mut conn)?;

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
            "SELECT connection_id, name, group_name, environment_tag_json, safety_profile, engine_kind,
                    endpoint_kind, endpoint_json, default_database, timezone_policy,
                    config_revision, updated_at
             FROM connection_profiles
             ORDER BY group_name ASC, name ASC",
        )
        .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
    let rows = stmt
        .query_map([], extract_profile_raw)
        .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
    let mut profiles = Vec::new();
    for row in rows {
        let raw = row.map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
        profiles.push(decode_profile_raw(raw)?);
    }
    Ok(profiles)
}

fn get_profile_inner(
    conn: &mut Connection,
    connection_id: &str,
) -> Result<Option<ConnectionProfile>, EngineError> {
    let raw = conn
        .query_row(
            "SELECT connection_id, name, group_name, environment_tag_json, safety_profile, engine_kind,
                    endpoint_kind, endpoint_json, default_database, timezone_policy,
                    config_revision, updated_at
             FROM connection_profiles WHERE connection_id = ?1",
            params![connection_id],
            extract_profile_raw,
        )
        .optional()
        .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
    raw.map(decode_profile_raw).transpose()
}

fn save_profile_inner(
    conn: &mut Connection,
    draft: ProfileDraft,
) -> Result<SaveProfileResult, EngineError> {
    if draft.name.trim().is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "连接名称不能为空。",
            "请填写连接名称后再保存。",
        ));
    }
    draft.endpoint.validate()?;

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
    let endpoint_json = serde_json::to_string(&draft.endpoint)
        .map_err(|e| storage_err(ExecutionPhase::Prepare, e.to_string()))?;
    let endpoint_kind_str = draft.endpoint.kind().as_slug();
    let endpoint_summary = draft.endpoint.summary_label();
    let safety_str = safety_to_str(draft.safety_profile);
    let engine_kind_str = draft.engine_kind.as_slug();

    conn.execute(
        "INSERT INTO connection_profiles (
            connection_id, name, group_name, environment_tag_json, safety_profile, engine_kind,
            endpoint_kind, endpoint_json, endpoint_summary,
            default_database, timezone_policy, config_revision, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(connection_id) DO UPDATE SET
            name = excluded.name,
            group_name = excluded.group_name,
            environment_tag_json = excluded.environment_tag_json,
            safety_profile = excluded.safety_profile,
            engine_kind = excluded.engine_kind,
            endpoint_kind = excluded.endpoint_kind,
            endpoint_json = excluded.endpoint_json,
            endpoint_summary = excluded.endpoint_summary,
            default_database = excluded.default_database,
            timezone_policy = excluded.timezone_policy,
            config_revision = excluded.config_revision,
            updated_at = excluded.updated_at",
        params![
            connection_id.0,
            draft.name,
            draft.group_name,
            env_json,
            safety_str,
            engine_kind_str,
            endpoint_kind_str,
            endpoint_json,
            endpoint_summary,
            draft.default_database,
            draft.timezone_policy,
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
            engine_kind: draft.engine_kind,
            endpoint: draft.endpoint,
            default_database: draft.default_database,
            timezone_policy: draft.timezone_policy,
            config_revision,
            updated_at: now,
        },
        revision_incremented,
    })
}

struct RawProfileRow {
    connection_id: String,
    name: String,
    group_name: String,
    env_json: String,
    safety_str: String,
    engine_kind_str: String,
    endpoint_kind_str: String,
    endpoint_json: String,
    default_database: Option<String>,
    timezone_policy: Option<String>,
    config_revision: i64,
    updated_at: String,
}

fn extract_profile_raw(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawProfileRow> {
    Ok(RawProfileRow {
        connection_id: row.get(0)?,
        name: row.get(1)?,
        group_name: row.get(2)?,
        env_json: row.get(3)?,
        safety_str: row.get(4)?,
        engine_kind_str: row.get(5)?,
        endpoint_kind_str: row.get(6)?,
        endpoint_json: row.get(7)?,
        default_database: row.get(8)?,
        timezone_policy: row.get(9)?,
        config_revision: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

fn parse_stored_engine_kind(raw: &str, context: &str) -> Result<EngineKind, EngineError> {
    EngineKind::from_slug_compat(raw).ok_or_else(|| {
        EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Readback,
            KnownEffect::None,
            false,
            format!("本地存储记录（{context}）包含当前版本无法识别的引擎类型 `{raw}`。"),
            "请升级至支持该数据库引擎的新版 TableRay，或检查本地 SQLite 数据完整性。",
        )
    })
}

fn decode_profile_raw(raw: RawProfileRow) -> Result<ConnectionProfile, EngineError> {
    let engine_kind = parse_stored_engine_kind(
        &raw.engine_kind_str,
        &format!("connection_profiles:{}", raw.connection_id),
    )?;
    let environment_tag: EnvironmentTag =
        serde_json::from_str(&raw.env_json).unwrap_or_else(|_| EnvironmentTag::dev());
    let endpoint: ConnectionEndpoint = serde_json::from_str(&raw.endpoint_json).map_err(|err| {
        EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Readback,
            KnownEffect::None,
            false,
            format!(
                "本地存储连接 `{}` 的端点定义（{}）无法解析：{err}",
                raw.connection_id, raw.endpoint_kind_str
            ),
            "请检查本地 SQLite 数据完整性或从备份恢复。",
        )
    })?;

    Ok(ConnectionProfile {
        connection_id: ConnectionId(raw.connection_id),
        name: raw.name,
        group_name: raw.group_name,
        environment_tag,
        safety_profile: str_to_safety(&raw.safety_str),
        engine_kind,
        endpoint,
        default_database: raw.default_database,
        timezone_policy: raw.timezone_policy,
        config_revision: raw.config_revision as u64,
        updated_at: raw.updated_at,
    })
}

fn map_history_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<QueryHistoryEntry> {
    Ok(QueryHistoryEntry {
        history_id: row.get(0)?,
        connection_id: ConnectionId(row.get(1)?),
        database_name: row.get(2)?,
        schema_name: row.get(3)?,
        sql_text: row.get(4)?,
        execution_status: row.get(5)?,
        duration_ms: row.get::<_, i64>(6)? as u64,
        row_count: row.get::<_, Option<i64>>(7)?.map(|v| v.max(0) as u64),
        error_summary: row.get(8)?,
        verification_id: row.get(9)?,
        executed_at: row.get(10)?,
    })
}

struct RawSavedQueryRow {
    saved_query_id: String,
    connection_id: Option<String>,
    engine_kind_str: String,
    title: String,
    database_name: Option<String>,
    schema_name: Option<String>,
    sql_text: String,
    folder_name: String,
    is_pinned: i64,
    created_at: String,
    updated_at: String,
    last_opened_at: Option<String>,
}

fn extract_saved_query_raw(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawSavedQueryRow> {
    Ok(RawSavedQueryRow {
        saved_query_id: row.get(0)?,
        connection_id: row.get(1)?,
        engine_kind_str: row.get(2)?,
        title: row.get(3)?,
        database_name: row.get(4)?,
        schema_name: row.get(5)?,
        sql_text: row.get(6)?,
        folder_name: row.get(7)?,
        is_pinned: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        last_opened_at: row.get(11)?,
    })
}

fn decode_saved_query_raw(raw: RawSavedQueryRow) -> Result<SavedQueryEntry, EngineError> {
    let engine_kind = if raw.engine_kind_str.eq_ignore_ascii_case("any") {
        None
    } else {
        Some(parse_stored_engine_kind(
            &raw.engine_kind_str,
            &format!("saved_queries:{}", raw.saved_query_id),
        )?)
    };
    Ok(SavedQueryEntry {
        saved_query_id: raw.saved_query_id,
        connection_id: raw.connection_id.map(ConnectionId),
        engine_kind,
        title: raw.title,
        database_name: raw.database_name,
        schema_name: raw.schema_name,
        sql_text: raw.sql_text,
        folder_name: raw.folder_name,
        is_pinned: raw.is_pinned != 0,
        created_at: raw.created_at,
        updated_at: raw.updated_at,
        last_opened_at: raw.last_opened_at,
    })
}

fn map_recent_sql_file_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RecentSqlFileEntry> {
    Ok(RecentSqlFileEntry {
        recent_file_id: row.get(0)?,
        connection_id: ConnectionId(row.get(1)?),
        file_path: row.get(2)?,
        display_name: row.get(3)?,
        last_opened_at: row.get(4)?,
    })
}

fn escape_like(input: &str) -> String {
    input
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

pub(super) fn map_verification_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<VerificationItem> {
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

pub(super) fn storage_err(phase: ExecutionPhase, detail: impl Into<String>) -> EngineError {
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
    fn initializes_all_schema_tables_wal_and_0600_mode() {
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
        // V001 (9 tables) + V002 (saved_queries, recent_sql_files) + V004 (import_resume_metadata) = 12 tables.
        assert_eq!(table_count, 12);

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
                engine_kind: EngineKind::MySql,
                endpoint: ConnectionEndpoint::Tcp {
                    host: "127.0.0.1".to_owned(),
                    port: 13306,
                    username: "tableray_ro".to_owned(),
                    tls_policy: tableray_domain::TlsPolicy::Disabled,
                    ssh_policy: tableray_domain::SshPolicy::None,
                    credential_ref: Some("cred_1".to_owned()),
                },
                default_database: Some("sales_dev".to_owned()),
                timezone_policy: None,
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
                engine_kind: saved.profile.engine_kind,
                endpoint: saved.profile.endpoint.clone(),
                default_database: saved.profile.default_database.clone(),
                timezone_policy: saved.profile.timezone_policy.clone(),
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
                engine_kind: renamed.profile.engine_kind,
                endpoint: renamed.profile.endpoint.clone(),
                default_database: renamed.profile.default_database.clone(),
                timezone_policy: renamed.profile.timezone_policy.clone(),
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
                None,
                "SELECT 1".to_owned(),
                "completed".to_owned(),
                12,
                Some(1),
                None,
                None,
            )
            .expect("record protected");
        assert!(skipped.is_none());

        let kept = store
            .record_query_history(
                SafetyProfile::Standard,
                saved.profile.connection_id.clone(),
                "sales_dev".to_owned(),
                None,
                "SELECT 2".to_owned(),
                "completed".to_owned(),
                15,
                Some(1),
                None,
                None,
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

    #[test]
    fn upgrades_v001_database_to_v002_with_backup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("tableray.db");
        {
            let conn = Connection::open(&db_path).expect("open raw v1");
            conn.execute_batch(MIGRATION_V001_SQL).expect("apply v1");
            conn.execute(
                "INSERT INTO query_history (history_id, connection_id, database_name, sql_text, execution_status, duration_ms, executed_at)
                 VALUES ('hist_legacy', 'conn_1', 'sales', 'SELECT 1', 'completed', 5, '2026-12-26T10:00:00Z')",
                [],
            )
            .expect("insert legacy history");
            conn.pragma_update(None, "user_version", 1_u32)
                .expect("set v1");
        }

        let store = LocalStore::open(dir.path()).expect("upgrade v1 -> v2");
        let has_backup = fs::read_dir(dir.path())
            .expect("read dir")
            .filter_map(Result::ok)
            .any(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("tableray.db.bak-v1-")
            });
        assert!(has_backup, "pre-upgrade v1 backup must be created");

        let page = store
            .search_query_history("conn_1".to_owned(), None, None, None, 20, 0)
            .expect("search upgraded history");
        assert_eq!(page.total_count, 1);
        assert_eq!(page.entries[0].history_id, "hist_legacy");
        assert!(page.entries[0].schema_name.is_none());
    }

    #[test]
    fn saved_queries_recent_files_and_history_search_roundtrip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LocalStore::open(dir.path()).expect("open store");

        let p1 = store
            .save_profile(ProfileDraft {
                connection_id: None,
                name: "Dev MySQL".to_owned(),
                group_name: "Local".to_owned(),
                environment_tag: EnvironmentTag::dev(),
                safety_profile: SafetyProfile::Standard,
                engine_kind: EngineKind::MySql,
                endpoint: ConnectionEndpoint::Tcp {
                    host: "127.0.0.1".to_owned(),
                    port: 3306,
                    username: "root".to_owned(),
                    tls_policy: tableray_domain::TlsPolicy::Disabled,
                    ssh_policy: tableray_domain::SshPolicy::None,
                    credential_ref: None,
                },
                default_database: Some("yantoo".to_owned()),
                timezone_policy: None,
            })
            .expect("save profile");
        let conn_id = p1.profile.connection_id.clone();

        // Saved queries: connection-scoped + dialect-scoped generic + pinning order.
        let sq_normal = store
            .upsert_saved_query(SavedQueryDraft {
                saved_query_id: None,
                connection_id: Some(conn_id.clone()),
                engine_kind: Some(EngineKind::MySql),
                title: "普通查询".to_owned(),
                database_name: Some("yantoo".to_owned()),
                schema_name: None,
                sql_text: "SELECT * FROM orders".to_owned(),
                folder_name: String::new(),
                is_pinned: false,
            })
            .expect("create normal saved query");
        let sq_pinned = store
            .upsert_saved_query(SavedQueryDraft {
                saved_query_id: None,
                connection_id: None,
                engine_kind: Some(EngineKind::MySql),
                title: "通用：查表体积".to_owned(),
                database_name: None,
                schema_name: None,
                sql_text: "SELECT table_name FROM information_schema.tables".to_owned(),
                folder_name: String::new(),
                is_pinned: true,
            })
            .expect("create pinned generic saved query");

        let listed = store
            .list_saved_queries(conn_id.0.clone(), EngineKind::MySql, None, None)
            .expect("list saved queries");
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].saved_query_id, sq_pinned.saved_query_id);
        assert_eq!(listed[1].saved_query_id, sq_normal.saved_query_id);

        // PostgreSQL dialect must not see MySQL-only generic saved queries.
        let pg_listed = store
            .list_saved_queries("conn_other".to_owned(), EngineKind::Postgres, None, None)
            .expect("list pg saved queries");
        assert!(pg_listed.is_empty());

        store
            .touch_saved_query_opened(sq_normal.saved_query_id.clone())
            .expect("touch opened");
        store
            .delete_saved_query(sq_normal.saved_query_id.clone())
            .expect("delete saved query");
        assert_eq!(
            store
                .list_saved_queries(conn_id.0.clone(), EngineKind::MySql, None, None)
                .expect("list after delete")
                .len(),
            1
        );

        // Recent SQL files upsert + dedupe + remove.
        let rf1 = store
            .record_recent_sql_file(conn_id.clone(), "/tmp/a.sql".to_owned(), "a.sql".to_owned())
            .expect("record rf1");
        let rf1_again = store
            .record_recent_sql_file(conn_id.clone(), "/tmp/a.sql".to_owned(), "a.sql".to_owned())
            .expect("dedupe rf1");
        assert_eq!(rf1.recent_file_id, rf1_again.recent_file_id);
        assert_eq!(
            store
                .list_recent_sql_files(conn_id.0.clone(), 10)
                .expect("list rf")
                .len(),
            1
        );
        store
            .remove_recent_sql_file(rf1.recent_file_id)
            .expect("remove rf");
        assert!(
            store
                .list_recent_sql_files(conn_id.0.clone(), 10)
                .expect("list rf empty")
                .is_empty()
        );

        // History search, filter, pagination, delete, clear.
        let h1 = store
            .record_query_history(
                SafetyProfile::Standard,
                conn_id.clone(),
                "yantoo".to_owned(),
                None,
                "SELECT * FROM agent_attachment".to_owned(),
                "completed".to_owned(),
                14,
                Some(26),
                None,
                None,
            )
            .expect("h1")
            .expect("h1 persisted");
        let _h2 = store
            .record_query_history(
                SafetyProfile::Standard,
                conn_id.clone(),
                "other_db".to_owned(),
                None,
                "UPDATE orders SET status = 'bad'".to_owned(),
                "failed".to_owned(),
                8,
                None,
                Some("Duplicate entry".to_owned()),
                None,
            )
            .expect("h2")
            .expect("h2 persisted");

        let failed_page = store
            .search_query_history(
                conn_id.0.clone(),
                None,
                Some("failed".to_owned()),
                None,
                10,
                0,
            )
            .expect("search failed");
        assert_eq!(failed_page.total_count, 1);
        assert_eq!(
            failed_page.entries[0].error_summary.as_deref(),
            Some("Duplicate entry")
        );

        let search_page = store
            .search_query_history(
                conn_id.0.clone(),
                Some("yantoo".to_owned()),
                None,
                Some("attachment".to_owned()),
                10,
                0,
            )
            .expect("search text");
        assert_eq!(search_page.total_count, 1);
        assert_eq!(search_page.entries[0].row_count, Some(26));

        store
            .delete_query_history_entry(h1.history_id)
            .expect("delete single history");
        let cleared = store
            .clear_query_history(conn_id.0.clone())
            .expect("clear history");
        assert_eq!(cleared, 1);
    }

    #[test]
    fn m5_upgrades_v1_fixture_to_v5_with_0600_backup_and_zero_data_loss() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("tableray.db");
        let seed_v1_sql = include_str!("../../../../../fixtures/sqlite/seed_v1.sql");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(MIGRATION_V001_SQL).unwrap();
            conn.execute_batch(seed_v1_sql).unwrap();
            conn.pragma_update(None, "user_version", 1_u32).unwrap();
        }

        let store = LocalStore::open(dir.path()).expect("v1 -> v5 upgrade");

        // Verify 0600 backup file created
        let backups: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("tableray.db.bak-v1-")
            })
            .collect();
        assert_eq!(backups.len(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(backups[0].path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Verify zero data loss across profile, workspace layout, and open verification item
        let prof = store
            .get_profile("conn_seed_v1_dev")
            .unwrap()
            .expect("v1 profile");
        assert_eq!(prof.name, "Seed V1 Dev MySQL");
        assert_eq!(prof.config_revision, 2);

        let verifs = store.list_verifications(false).unwrap();
        assert_eq!(verifs.len(), 1);
        assert_eq!(verifs[0].verification_id, "ver_seed_v1_open");

        let (version, mig_count): (u32, i64) = store
            .exec_sync(|conn| {
                let v: u32 = conn
                    .query_row("PRAGMA user_version", [], |r| r.get(0))
                    .unwrap();
                let c: i64 = conn
                    .query_row("SELECT COUNT(*) FROM format_migrations", [], |r| r.get(0))
                    .unwrap();
                Ok((v, c))
            })
            .unwrap();
        assert_eq!(version, CURRENT_SCHEMA_VERSION);
        assert!(mig_count >= 4);
    }

    #[test]
    fn m5_upgrades_v4_fixture_to_v5_with_0600_backup_and_zero_data_loss() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("tableray.db");
        let seed_v4_sql = include_str!("../../../../../fixtures/sqlite/seed_v4.sql");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(MIGRATION_V001_SQL).unwrap();
            conn.execute_batch(MIGRATION_V002_SQL).unwrap();
            conn.execute_batch(MIGRATION_V003_SQL).unwrap();
            conn.execute_batch(MIGRATION_V004_SQL).unwrap();
            conn.execute_batch(seed_v4_sql).unwrap();
            conn.pragma_update(None, "user_version", 4_u32).unwrap();
        }

        let store = LocalStore::open(dir.path()).expect("v4 -> v5 upgrade");

        let backups: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("tableray.db.bak-v4-")
            })
            .collect();
        assert_eq!(backups.len(), 1);

        let prof = store
            .get_profile("conn_seed_v4_pg")
            .unwrap()
            .expect("v4 profile");
        assert_eq!(prof.name, "Seed V4 Test PG17");

        let saved = store
            .list_saved_queries(
                "conn_seed_v4_pg".to_owned(),
                EngineKind::Postgres,
                None,
                None,
            )
            .unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].title, "订单巡检");

        let resume_meta: Option<String> = store
            .exec_sync(|conn| {
                let meta: Option<String> = conn
                    .query_row(
                        "SELECT payload_json FROM import_resume_metadata WHERE task_id = 'task_seed_v4_imp'",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap();
                Ok(meta)
            })
            .unwrap();
        assert!(resume_meta.unwrap_or_default().contains("committed_rows"));
    }

    #[test]
    fn m5_downgrade_refuses_v99_with_zero_byte_mutation_and_no_wal_files() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("tableray.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(MIGRATION_V001_SQL).unwrap();
            conn.pragma_update(None, "user_version", 99_u32).unwrap();
        }

        let bytes_before = fs::read(&db_path).unwrap();
        let hash_before = sha256_hex(&bytes_before);

        let err = LocalStore::open(dir.path()).expect_err("v99 must be rejected");
        assert_eq!(err.category, ErrorCategory::Protocol);
        assert!(err.to_string().contains("v99"));

        let bytes_after = fs::read(&db_path).unwrap();
        let hash_after = sha256_hex(&bytes_after);
        assert_eq!(
            hash_before, hash_after,
            "v99 database file MUST NOT be mutated"
        );
        assert!(!dir.path().join("tableray.db-wal").exists());
        assert!(!dir.path().join("tableray.db-shm").exists());
    }

    #[test]
    fn m5_migration_failure_rolls_back_and_preserves_backup_for_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("tableray.db");
        {
            // Construct a v1 database that is missing `change_plans` so V003 CREATE INDEX fails mid-upgrade.
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(MIGRATION_V001_SQL).unwrap();
            conn.execute_batch("DROP TABLE change_plans;").unwrap();
            conn.pragma_update(None, "user_version", 1_u32).unwrap();
        }

        let err = LocalStore::open(dir.path()).expect_err("broken schema must fail migration");
        assert_eq!(err.category, ErrorCategory::Internal);

        // Transaction rolled back -> user_version stays at 1
        let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let ver: u32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 1);

        // Automatic pre-upgrade backup exists and is intact
        let backups: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("tableray.db.bak-v1-")
            })
            .collect();
        assert_eq!(backups.len(), 1);
    }

    #[test]
    fn me1_upgrades_v5_fixture_to_v6_preserving_fk_children_and_normalizing_engine_kind() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("tableray.db");
        let seed_v5_sql = include_str!("../../../../../fixtures/sqlite/seed_v5.sql");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
            conn.execute_batch(MIGRATION_V001_SQL).unwrap();
            conn.execute_batch(MIGRATION_V002_SQL).unwrap();
            conn.execute_batch(MIGRATION_V003_SQL).unwrap();
            conn.execute_batch(MIGRATION_V004_SQL).unwrap();
            conn.execute_batch(MIGRATION_V005_SQL).unwrap();
            conn.execute_batch(seed_v5_sql).unwrap();
            conn.pragma_update(None, "user_version", 5_u32).unwrap();
        }

        let store = LocalStore::open(dir.path()).expect("v5 -> v6 upgrade");

        // 1. Verify 0600 backup file created
        let backups: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("tableray.db.bak-v5-")
            })
            .collect();
        assert_eq!(backups.len(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(backups[0].path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        // 2. Verify profiles normalized (`mysql84 -> mysql`, `postgres17 -> postgres`)
        let mysql_p = store
            .get_profile("conn_seed_v5_mysql")
            .unwrap()
            .expect("v5 mysql");
        assert_eq!(mysql_p.engine_kind, EngineKind::MySql);
        let pg_p = store
            .get_profile("conn_seed_v5_pg")
            .unwrap()
            .expect("v5 pg");
        assert_eq!(pg_p.engine_kind, EngineKind::Postgres);

        // 3. Critical ADR-0014 assertion: ZERO FK cascade data loss across all 3 child tables!
        let (ws_cnt, sq_cnt, rf_cnt, snap_engine_kind, fk_enabled): (i64, i64, i64, String, i64) =
            store
                .exec_sync(|conn| {
                    let ws: i64 = conn
                        .query_row("SELECT COUNT(*) FROM workspace_layouts", [], |r| r.get(0))
                        .unwrap();
                    let sq: i64 = conn
                        .query_row("SELECT COUNT(*) FROM saved_queries", [], |r| r.get(0))
                        .unwrap();
                    let rf: i64 = conn
                        .query_row("SELECT COUNT(*) FROM recent_sql_files", [], |r| r.get(0))
                        .unwrap();
                    let snap_ek: String = conn
                        .query_row(
                            "SELECT engine_kind FROM schema_snapshots WHERE snapshot_id = 'snap_seed_v5_mysql'",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap();
                    let fk: i64 = conn
                        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
                        .unwrap();
                    Ok((ws, sq, rf, snap_ek, fk))
                })
                .unwrap();
        assert_eq!(ws_cnt, 2, "workspace_layouts must survive V006 rebuild");
        assert_eq!(sq_cnt, 3, "saved_queries must survive V006 rebuild");
        assert_eq!(rf_cnt, 2, "recent_sql_files must survive V006 rebuild");
        assert_eq!(snap_engine_kind, "mysql");
        assert_eq!(fk_enabled, 1, "PRAGMA foreign_keys must be restored to ON");

        // 4. Verify saved_queries includes normalized + 'any'
        let mysql_sq = store
            .list_saved_queries(
                "conn_seed_v5_mysql".to_owned(),
                EngineKind::MySql,
                None,
                None,
            )
            .unwrap();
        assert_eq!(mysql_sq.len(), 2); // mysql + any
        let pg_sq = store
            .list_saved_queries(
                "conn_seed_v5_pg".to_owned(),
                EngineKind::Postgres,
                None,
                None,
            )
            .unwrap();
        assert_eq!(pg_sq.len(), 2); // postgres + any

        // 5. Verify SQLite open CHECK accepts future engine slugs, while Rust storage
        // strictly returns ErrorCategory::Protocol rather than silently falling back to MySQL.
        store
            .exec_sync(|conn| {
                conn.execute(
                    "INSERT INTO connection_profiles (
                        connection_id, name, group_name, environment_tag_json, safety_profile, engine_kind,
                        endpoint_kind, endpoint_json, endpoint_summary,
                        default_database, timezone_policy, config_revision, updated_at
                     ) VALUES (
                        'conn_future_unknown', 'Future Engine', 'test', '{}', 'standard', 'future_unknown_db',
                        'local_file', '{\"kind\":\"local_file\",\"file_path\":\"/tmp/future.db\"}', '/tmp/future.db',
                        NULL, NULL, 1, '2027-01-02T00:00:00Z'
                     )",
                    [],
                )
                .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
                Ok(())
            })
            .expect("SQLite V007 CHECK must accept arbitrary non-empty engine_kind");

        let unknown_err = store
            .get_profile("conn_future_unknown")
            .expect_err("Rust storage must reject unknown engine_kind slug");
        assert_eq!(unknown_err.category, ErrorCategory::Protocol);
    }

    #[test]
    fn me2_upgrades_v6_fixture_to_v7_converting_tcp_endpoints_and_preserving_fk_children() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("tableray.db");
        let seed_v6_sql = include_str!("../../../../../fixtures/sqlite/seed_v6.sql");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
            conn.execute_batch(MIGRATION_V001_SQL).unwrap();
            conn.execute_batch(MIGRATION_V002_SQL).unwrap();
            conn.execute_batch(MIGRATION_V003_SQL).unwrap();
            conn.execute_batch(MIGRATION_V004_SQL).unwrap();
            conn.execute_batch(MIGRATION_V005_SQL).unwrap();
            conn.execute_batch(MIGRATION_V006_SQL).unwrap();
            conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
            conn.execute_batch(seed_v6_sql).unwrap();
            conn.pragma_update(None, "user_version", 6_u32).unwrap();
        }

        let store = LocalStore::open(dir.path()).expect("v6 -> v7 upgrade");

        let backups: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("tableray.db.bak-v6-")
            })
            .collect();
        assert_eq!(backups.len(), 1);

        let mysql_p = store
            .get_profile("conn_seed_v6_mysql")
            .unwrap()
            .expect("v6 mysql");
        assert_eq!(mysql_p.engine_kind, EngineKind::MySql);
        assert_eq!(mysql_p.endpoint_summary(), "127.0.0.1:13306");
        assert_eq!(mysql_p.credential_ref(), Some("cred_v6_mysql"));

        let pg_p = store
            .get_profile("conn_seed_v6_pg")
            .unwrap()
            .expect("v6 pg");
        assert_eq!(pg_p.engine_kind, EngineKind::Postgres);
        assert!(matches!(
            pg_p.endpoint,
            ConnectionEndpoint::Tcp {
                ref host,
                port: 5432,
                tls_policy: tableray_domain::TlsPolicy::VerifyFull { custom_ca_pem: None },
                ..
            } if host == "db.example.internal"
        ));

        // Verify polymorphic LocalFile and CloudHttp profiles persist cleanly on V007.
        let sqlite_saved = store
            .save_profile(ProfileDraft {
                connection_id: None,
                name: "Local SQLite".to_owned(),
                group_name: "Embedded".to_owned(),
                environment_tag: EnvironmentTag::dev(),
                safety_profile: SafetyProfile::Standard,
                engine_kind: EngineKind::Sqlite,
                endpoint: ConnectionEndpoint::LocalFile {
                    file_path: "/tmp/tableray/sample.sqlite".to_owned(),
                    open_read_only: false,
                    create_if_missing: true,
                    enable_foreign_keys: true,
                    busy_timeout_ms: 5000,
                },
                default_database: None,
                timezone_policy: None,
            })
            .expect("save sqlite profile");
        assert_eq!(sqlite_saved.profile.engine_kind, EngineKind::Sqlite);
        assert_eq!(
            sqlite_saved.profile.endpoint_summary(),
            "…/tableray/sample.sqlite"
        );

        let (ws_cnt, sq_cnt, rf_cnt, fk_enabled): (i64, i64, i64, i64) = store
            .exec_sync(|conn| {
                let ws = conn
                    .query_row("SELECT COUNT(*) FROM workspace_layouts", [], |r| r.get(0))
                    .unwrap();
                let sq = conn
                    .query_row("SELECT COUNT(*) FROM saved_queries", [], |r| r.get(0))
                    .unwrap();
                let rf = conn
                    .query_row("SELECT COUNT(*) FROM recent_sql_files", [], |r| r.get(0))
                    .unwrap();
                let fk = conn
                    .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
                    .unwrap();
                Ok((ws, sq, rf, fk))
            })
            .unwrap();
        assert_eq!(ws_cnt, 2);
        assert_eq!(sq_cnt, 1);
        assert_eq!(rf_cnt, 1);
        assert_eq!(fk_enabled, 1);
    }
}
