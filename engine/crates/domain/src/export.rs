use serde::{Deserialize, Serialize};

use crate::{
    BrowseSpec, ColumnMeta, ConnectionId, DialectSqlDumpEmitter, EngineKind, ObjectIdentity,
    RowIdentity, TypedRow, UncoveredSchemaItem,
};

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

/// Text file character encoding (`ADR-0013`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextFileEncoding {
    #[default]
    Utf8,
    /// UTF-8 with BOM (`0xEF 0xBB 0xBF`) so Excel auto-detects UTF-8 for CJK CSV files.
    Utf8Bom,
}

/// Line ending style for text and SQL exports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineEnding {
    #[default]
    Crlf,
    Lf,
}

impl LineEnding {
    #[must_use]
    pub const fn as_bytes(self) -> &'static [u8] {
        match self {
            Self::Crlf => b"\r\n",
            Self::Lf => b"\n",
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Crlf => "\r\n",
            Self::Lf => "\n",
        }
    }
}

/// Serialization format for `Blob` / `Unknown` binary columns in text/JSON exports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BinaryEncoding {
    #[default]
    HexPrefixed,
    Base64,
}

/// JSON export layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JsonExportStyle {
    JsonArray,
    Ndjson,
}

/// What sections a SQL script export emits (`ADR-0013`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SqlDumpContent {
    StructureOnly,
    DataOnly,
    StructureAndData,
}

/// INSERT statement layout for SQL script export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "style", rename_all = "snake_case")]
pub enum SqlInsertStyle {
    /// One `INSERT INTO ... VALUES (...);` per row.
    SingleRow,
    /// Multi-row batched `INSERT INTO ... VALUES (...), (...);`.
    Extended {
        max_rows_per_stmt: u32,
        max_bytes_per_stmt: u32,
    },
    /// Dialect conflict-ignoring insert (`INSERT IGNORE` on MySQL, `ON CONFLICT DO NOTHING` on PG).
    InsertIgnore {
        max_rows_per_stmt: u32,
        max_bytes_per_stmt: u32,
    },
}

/// Configuration for dialect-aware SQL script export & quick SQL dump (`ADR-0013`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlExportOptions {
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    pub content: SqlDumpContent,
    pub insert_style: SqlInsertStyle,
    pub include_column_names: bool,
    pub include_drop_table: bool,
    /// PostgreSQL only: emit `DROP TABLE IF EXISTS ... CASCADE` (high risk, off by default).
    pub drop_cascade: bool,
    pub wrap_in_transaction: bool,
    /// MySQL: emit `SET FOREIGN_KEY_CHECKS = 0` / restore around dump.
    pub disable_foreign_key_checks: bool,
    /// MySQL: preserve `AUTO_INCREMENT`; PG: emit `setval(...)` after data rows.
    pub sync_auto_increment_or_sequence: bool,
    /// Include indexes, foreign keys, and table/column comments in DDL.
    pub include_indexes_and_constraints: bool,
    /// Optional target table override (used when exporting arbitrary SQL query results as `INSERT`).
    pub override_target_table_name: Option<String>,
    pub line_ending: LineEnding,
}

impl SqlExportOptions {
    #[must_use]
    pub fn quick_dump(engine_kind: EngineKind, content: SqlDumpContent) -> Self {
        Self::quick_dump_with_fk_default(
            engine_kind,
            content,
            matches!(engine_kind, EngineKind::MySql | EngineKind::MariaDb),
        )
    }

    #[must_use]
    pub fn quick_dump_for_emitter(
        emitter: &dyn DialectSqlDumpEmitter,
        content: SqlDumpContent,
    ) -> Self {
        Self::quick_dump_with_fk_default(
            emitter.engine_kind(),
            content,
            emitter.default_disable_foreign_key_checks(),
        )
    }

    #[must_use]
    pub fn quick_dump_with_fk_default(
        engine_kind: EngineKind,
        content: SqlDumpContent,
        disable_foreign_key_checks: bool,
    ) -> Self {
        Self {
            engine_kind,
            content,
            insert_style: SqlInsertStyle::Extended {
                max_rows_per_stmt: 500,
                max_bytes_per_stmt: 1_048_576,
            },
            include_column_names: true,
            include_drop_table: false,
            drop_cascade: false,
            wrap_in_transaction: true,
            disable_foreign_key_checks,
            sync_auto_increment_or_sequence: true,
            include_indexes_and_constraints: true,
            override_target_table_name: None,
            line_ending: LineEnding::Lf,
        }
    }
}

const fn default_quote_char() -> u8 {
    b'"'
}

/// Export format specification (`blueprint.md §8.1`, `ADR-0013`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "format", rename_all = "snake_case")]
pub enum ExportFormat {
    Csv {
        mode: CsvExportMode,
        null_sentinel: CsvNullSentinel,
        include_header: bool,
        delimiter: u8,
        #[serde(default = "default_quote_char")]
        quote_char: u8,
        #[serde(default)]
        line_ending: LineEnding,
        #[serde(default)]
        encoding: TextFileEncoding,
        #[serde(default)]
        binary_encoding: BinaryEncoding,
    },
    Json {
        style: JsonExportStyle,
        #[serde(default)]
        pretty_print: bool,
        preserve_big_numbers_as_string: bool,
        #[serde(default)]
        binary_encoding: BinaryEncoding,
    },
    SqlScript {
        options: SqlExportOptions,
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

/// Single table entry inside a multi-table export / SQL dump (`ADR-0013`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableExportItem {
    pub target: ObjectIdentity,
    pub selected_columns: Option<Vec<String>>,
    pub browse_spec: Option<BrowseSpec>,
}

/// Mutually exclusive export scope (`blueprint.md §8.1–§8.2`, `ADR-0013`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum ExportScope {
    Selection {
        #[serde(default)]
        connection_id: Option<ConnectionId>,
        #[serde(default)]
        config_revision: Option<u64>,
        #[serde(default)]
        source_identity: Option<ObjectIdentity>,
        columns: Vec<ColumnMeta>,
        rows: Vec<TypedRow>,
        unloaded_locators: Vec<UnloadedCellLocator>,
        #[serde(default)]
        selected_columns: Option<Vec<String>>,
    },
    LoadedBuffer {
        #[serde(default)]
        source_identity: Option<ObjectIdentity>,
        columns: Vec<ColumnMeta>,
        rows: Vec<TypedRow>,
        is_truncated: bool,
        #[serde(default)]
        selected_columns: Option<Vec<String>>,
    },
    FullTableBrowse {
        connection_id: ConnectionId,
        config_revision: u64,
        browse_spec: BrowseSpec,
        #[serde(default)]
        selected_columns: Option<Vec<String>>,
        #[serde(default)]
        consistent_snapshot: bool,
    },
    FullConfirmedQuery {
        connection_id: ConnectionId,
        config_revision: u64,
        database: String,
        schema: Option<String>,
        confirmed_sql: String,
        #[serde(default)]
        selected_columns: Option<Vec<String>>,
    },
    MultiTable {
        connection_id: ConnectionId,
        config_revision: u64,
        tables: Vec<TableExportItem>,
        consistent_snapshot: bool,
        continue_on_table_error: bool,
    },
}

/// Complete export specification passed to `start_export` / `preview_export_sample`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportSpec {
    pub scope: ExportScope,
    pub format: ExportFormat,
    pub target_label: String,
}

/// Live preview of encoding semantics (`NULL` vs `""`, formula escaping, big-number fidelity, SQL DDL/DML).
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
    #[serde(default)]
    pub uncovered_summary: Vec<String>,
}

/// Header metadata passed to `DialectSqlDumpEmitter::emit_file_header`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlDumpHeaderContext {
    pub dialect_label: String,
    pub source_summary: String,
    pub generated_at_utc: String,
    pub consistent_snapshot: bool,
    pub uncovered_items: Vec<UncoveredSchemaItem>,
}

/// Clipboard quick-copy formats for data grids (`ADR-0013`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CopyAsFormat {
    Tsv {
        include_header: bool,
        header_only: bool,
    },
    Csv {
        include_header: bool,
        mode: CsvExportMode,
    },
    Json {
        pretty: bool,
        preserve_big_numbers_as_string: bool,
    },
    SqlInsert {
        include_column_names: bool,
        extended: bool,
    },
    SqlUpdate,
    MarkdownTable,
}

/// Input payload for `format_rows_copy_as` so clipboard formatting shares exact `TypedValue` + dialect logic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyAsRequest {
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    pub target: Option<ObjectIdentity>,
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<TypedRow>,
    pub primary_key_columns: Vec<String>,
    pub format: CopyAsFormat,
}
