use serde::{Deserialize, Serialize};

use crate::{BrowseSpec, ColumnMeta, ConnectionId, RowIdentity, TypedRow};

/// CSV encoding mode (`blueprint.md §8.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CsvExportMode {
    /// Default RFC 4180 lossless round-trip interchange mode.
    Rfc4180Lossless,
    /// Prefixes formula-triggering text cells (`= + - @ \t \r`) with `'` for spreadsheet safety.
    SpreadsheetSafe,
}

/// Explicit CSV representation for SQL `NULL` (distinct from `EmptyString` `""`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CsvNullSentinel {
    /// Unquoted empty field `,` (while `EmptyString` emits `""`).
    EmptyUnquoted,
    /// Explicit sentinel such as `\N` or `NULL`.
    Custom { token: String },
}

/// JSON export layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JsonExportStyle {
    JsonArray,
    Ndjson,
}

/// Export format specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "format", rename_all = "snake_case")]
pub enum ExportFormat {
    Csv {
        mode: CsvExportMode,
        null_sentinel: CsvNullSentinel,
        include_header: bool,
        delimiter: u8,
    },
    Json {
        style: JsonExportStyle,
        preserve_big_numbers_as_string: bool,
    },
}

/// Locator enabling on-demand reload of `TypedValue::Unloaded` cells inside a selection export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnloadedCellLocator {
    pub row_index: u32,
    pub column_ordinal: u32,
    pub column_name: String,
    pub row_identity: RowIdentity,
}

/// Mutually exclusive export scope (`blueprint.md §8.1–§8.2`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum ExportScope {
    Selection {
        columns: Vec<ColumnMeta>,
        rows: Vec<TypedRow>,
        unloaded_locators: Vec<UnloadedCellLocator>,
    },
    LoadedBuffer {
        columns: Vec<ColumnMeta>,
        rows: Vec<TypedRow>,
        is_truncated: bool,
    },
    FullTableBrowse {
        connection_id: ConnectionId,
        config_revision: u64,
        browse_spec: BrowseSpec,
    },
    FullConfirmedQuery {
        connection_id: ConnectionId,
        config_revision: u64,
        database: String,
        schema: Option<String>,
        confirmed_sql: String,
    },
}

/// Complete export specification passed to `start_export` / `preview_export_sample`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportSpec {
    pub scope: ExportScope,
    pub format: ExportFormat,
    pub target_label: String,
}

/// Live preview of encoding semantics (`NULL` vs `""`, formula escaping, big-number fidelity).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportPreviewSample {
    pub preview_text: String,
    pub warnings: Vec<String>,
}

/// Terminal summary of a streaming atomic export task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportOutcome {
    pub task_id: String,
    pub rows_written: u64,
    pub bytes_written: u64,
    pub output_path: String,
    pub cancelled: bool,
}
