use std::fmt::Write as _;

use tableray_domain::{
    ColumnDefaultKind, ColumnMeta, CompareEndpointIdentity, CompiledDdlSteps, CreateTableDraft,
    DdlPlanStep, DdlStepTargetKind, DialectColumnMeta, DialectDdlPlanner, DialectIndexMeta,
    DialectNormalizer, DialectSqlDumpEmitter, DialectSqlEmitter, DialectSyntax, DialectTableMeta,
    EmittedMigrationSql, EngineError, EngineFeatureFlags, EngineKind, ErrorCategory,
    ExecutionPhase, IndexKind, KnownEffect, NormalizedColumnMeta, NormalizedColumnSpec,
    NormalizedDefaultKind, NormalizedIndexKeyPart, NormalizedIndexMeta, NormalizedIndexSpec,
    NormalizedTableMeta, NormalizedTableSpec, NormalizedTypeFamily, ObjectIdentity, PrecheckItem,
    SchemaDiffItem, SchemaRiskLevel, ServerVersion, SqlDumpContent, SqlDumpHeaderContext,
    SqlExportOptions, SqlInsertStyle, SqlLexerProfile, TableSchemaDraft, TableSchemaSnapshot,
    TypedValue, UncoveredSchemaItem, format_column_default_clause, quote_pg_ident,
    quote_sql_string, validate_sql_identifier,
};

#[derive(Debug, Default, Clone, Copy)]
pub struct LibSqlSyntax;

impl DialectSyntax for LibSqlSyntax {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::LibSql
    }

    fn default_port(&self) -> u16 {
        443
    }

    fn uses_schema_namespace(&self) -> bool {
        false
    }

    fn default_schema_name(&self) -> Option<&'static str> {
        None
    }

    fn requires_reconnect_on_database_switch(&self) -> bool {
        false
    }

    fn quote_identifier(&self, ident: &str) -> String {
        quote_pg_ident(ident)
    }

    fn qualify_object(&self, target: &ObjectIdentity) -> String {
        let db = if target.database.trim().is_empty() {
            "main"
        } else {
            target.database.as_str()
        };
        format!(
            "{}.{}",
            quote_pg_ident(db),
            quote_pg_ident(&target.object_name)
        )
    }

    fn bind_placeholder(&self, _one_based_index: usize) -> String {
        "?".to_owned()
    }

    fn case_insensitive_like_op(&self) -> &'static str {
        "LIKE"
    }

    fn supports_drop_table_cascade(&self) -> bool {
        false
    }

    fn emit_empty_insert_sql(&self, qualified_table: &str) -> String {
        format!("INSERT INTO {qualified_table} DEFAULT VALUES;")
    }

    fn empty_table_meta_fallback(&self) -> DialectTableMeta {
        DialectTableMeta::Generic {
            storage_engine: Some("libSQL".to_owned()),
            summary: None,
        }
    }

    fn lexer_profile(&self) -> SqlLexerProfile {
        SqlLexerProfile::sqlite_default()
    }

    fn format_preview_literal(&self, value: &TypedValue) -> String {
        match value {
            TypedValue::Null => "NULL".to_owned(),
            TypedValue::EmptyString => "''".to_owned(),
            TypedValue::DbDefault => "DEFAULT".to_owned(),
            TypedValue::Int64(v) => v.to_string(),
            TypedValue::UInt64(v) => v.to_string(),
            TypedValue::Decimal { raw, .. } => raw.clone(),
            TypedValue::Text(s) | TypedValue::Temporal { raw: s, .. } => quote_sql_string(s),
            TypedValue::Blob { bytes, .. } => format!("X'{}'", encode_hex_lower(bytes)),
            TypedValue::Unknown { raw_bytes, .. } => {
                format!("/* unknown 0x{} */", encode_hex_lower(raw_bytes))
            }
            TypedValue::Unloaded { byte_len, .. } => format!("/* unloaded {byte_len} B */"),
        }
    }

    fn sample_preview_create_table_sql(&self) -> &'static str {
        "CREATE TABLE \"notes\" (\"id\" INTEGER PRIMARY KEY AUTOINCREMENT, \"body\" TEXT NOT NULL);"
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct LibSqlDdlPlanner;

impl DialectDdlPlanner for LibSqlDdlPlanner {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::LibSql
    }

    fn supports_transactional_ddl(&self) -> bool {
        true
    }

    fn compile_alter_table_steps(
        &self,
        _snapshot: Option<&TableSchemaSnapshot>,
        draft: &TableSchemaDraft,
        _server_version: Option<&ServerVersion>,
        _features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError> {
        let tbl = quote_pg_ident(&draft.target.object_name);
        let mut steps = Vec::new();
        let mut idx = 0u32;
        for col in &draft.add_columns {
            validate_sql_identifier(&col.name, "column")?;
            let def = format_column_default_clause(
                EngineKind::LibSql,
                &col.data_type,
                &col.default_value,
            );
            let null_kw = if col.nullable { "" } else { " NOT NULL" };
            steps.push(DdlPlanStep {
                step_index: idx,
                target_kind: DdlStepTargetKind::AddColumn,
                target_name: col.name.clone(),
                summary: format!("新增列 {} ({})", col.name, col.data_type),
                sql: format!(
                    "ALTER TABLE {tbl} ADD COLUMN {} {}{null_kw}{def};",
                    quote_pg_ident(&col.name),
                    col.data_type.trim()
                ),
                risk_level: SchemaRiskLevel::Low,
                requires_confirmation: false,
                requires_non_tx: false,
                risk_reason: None,
            });
            idx += 1;
        }
        for col_name in &draft.drop_columns {
            validate_sql_identifier(col_name, "column")?;
            steps.push(DdlPlanStep {
                step_index: idx,
                target_kind: DdlStepTargetKind::DropColumn,
                target_name: col_name.clone(),
                summary: format!("删除列 {col_name}"),
                sql: format!(
                    "ALTER TABLE {tbl} DROP COLUMN {};",
                    quote_pg_ident(col_name)
                ),
                risk_level: SchemaRiskLevel::High,
                requires_confirmation: true,
                requires_non_tx: false,
                risk_reason: Some("删除列将永久移除数据。".to_owned()),
            });
            idx += 1;
        }
        Ok(CompiledDdlSteps {
            steps,
            post_apply_target: draft.target.clone(),
            transaction_notice: "LibSQL 单表 DDL 在阶段二封顶为 PlanOnly（仅计划预览）。"
                .to_owned(),
            warnings: Vec::new(),
        })
    }

    fn compile_create_table_steps(
        &self,
        draft: &CreateTableDraft,
        _server_version: Option<&ServerVersion>,
        _features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError> {
        validate_sql_identifier(&draft.target.object_name, "table")?;
        if draft.columns.is_empty() {
            return Err(EngineError::new(
                ErrorCategory::Syntax,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "建表草案至少需要包含一列。",
                "请先添加列定义。",
            ));
        }
        let tbl = quote_pg_ident(&draft.target.object_name);
        let mut defs = Vec::with_capacity(draft.columns.len());
        for col in &draft.columns {
            validate_sql_identifier(&col.name, "column")?;
            let null_kw = if col.nullable { "" } else { " NOT NULL" };
            let def = format_column_default_clause(
                EngineKind::LibSql,
                &col.data_type,
                &col.default_value,
            );
            defs.push(format!(
                "{} {}{null_kw}{def}",
                quote_pg_ident(&col.name),
                col.data_type.trim()
            ));
        }
        Ok(CompiledDdlSteps {
            steps: vec![DdlPlanStep {
                step_index: 0,
                target_kind: DdlStepTargetKind::CreateTable,
                target_name: draft.target.object_name.clone(),
                summary: format!("新建 LibSQL 表 {}", draft.target.object_name),
                sql: format!("CREATE TABLE {tbl} (\n  {}\n);", defs.join(",\n  ")),
                risk_level: SchemaRiskLevel::Low,
                requires_confirmation: false,
                requires_non_tx: false,
                risk_reason: None,
            }],
            post_apply_target: draft.target.clone(),
            transaction_notice: "LibSQL 建表在阶段二封顶为 PlanOnly。".to_owned(),
            warnings: Vec::new(),
        })
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct LibSqlNormalizer;

impl DialectNormalizer for LibSqlNormalizer {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::LibSql
    }

    fn normalize_table(&self, snapshot: &TableSchemaSnapshot) -> NormalizedTableSpec {
        let table_meta = match &snapshot.table_meta {
            DialectTableMeta::Generic {
                storage_engine,
                summary,
            } => NormalizedTableMeta::Generic {
                storage_engine: storage_engine.clone(),
                summary: summary.clone(),
            },
            _ => NormalizedTableMeta::Generic {
                storage_engine: Some("libSQL".to_owned()),
                summary: None,
            },
        };
        let columns = snapshot
            .columns
            .iter()
            .map(|c| NormalizedColumnSpec {
                ordinal: c.ordinal,
                name: c.name.clone(),
                canonical_type: c.data_type.to_ascii_uppercase(),
                raw_type: c.data_type.clone(),
                type_family: NormalizedTypeFamily::Other,
                char_max_length: None,
                nullable: c.nullable,
                default_value: match &c.default_value {
                    ColumnDefaultKind::None => NormalizedDefaultKind::None,
                    ColumnDefaultKind::Null => NormalizedDefaultKind::Null,
                    ColumnDefaultKind::Literal(v) => NormalizedDefaultKind::Literal(v.clone()),
                    ColumnDefaultKind::Expression(v) => {
                        NormalizedDefaultKind::Expression(v.clone())
                    }
                },
                is_primary_key: c.is_primary_key,
                is_generated: matches!(
                    &c.dialect_meta,
                    DialectColumnMeta::Generic {
                        generation_kind: Some(_),
                        ..
                    }
                ),
                comment: c.comment.clone(),
                dialect_meta: NormalizedColumnMeta::Generic {
                    extra: None,
                    generation_expression: None,
                    generation_kind: None,
                },
            })
            .collect();
        let indexes = snapshot
            .indexes
            .iter()
            .map(|i| NormalizedIndexSpec {
                name: i.name.clone(),
                kind: i.kind,
                method: i.method.clone(),
                key_parts: i
                    .key_parts
                    .iter()
                    .map(|kp| NormalizedIndexKeyPart {
                        ordinal: kp.ordinal,
                        column_name: kp.column_name.clone(),
                        expression: kp.expression.clone(),
                        direction: kp.direction,
                        prefix_length: kp.prefix_length,
                        nulls_order: None,
                    })
                    .collect(),
                include_columns: i.include_columns.clone(),
                comment: i.comment.clone(),
                dialect_meta: match &i.dialect_meta {
                    DialectIndexMeta::Generic {
                        is_unique,
                        partial_predicate,
                    } => NormalizedIndexMeta::Generic {
                        is_unique: *is_unique,
                        partial_predicate: partial_predicate.clone(),
                    },
                    _ => NormalizedIndexMeta::Generic {
                        is_unique: i.kind == IndexKind::Unique,
                        partial_predicate: None,
                    },
                },
                is_supported_for_migration: false,
                unsupported_reason: Some("LibSQL 结构迁移在阶段二仅生成计划预览。".to_owned()),
            })
            .collect();
        NormalizedTableSpec {
            schema: None,
            table_name: snapshot.identity.object_name.clone(),
            comment: snapshot.comment.clone(),
            columns,
            indexes,
            primary_key_columns: snapshot
                .columns
                .iter()
                .filter(|c| c.is_primary_key)
                .map(|c| c.name.clone())
                .collect(),
            foreign_keys: snapshot.foreign_keys.clone(),
            check_constraints: snapshot.check_constraints.clone(),
            triggers: snapshot.triggers.clone(),
            table_meta,
            uncovered_items: snapshot.uncovered_items.clone(),
        }
    }

    fn are_columns_rename_compatible(
        &self,
        dropped: &NormalizedColumnSpec,
        added: &NormalizedColumnSpec,
    ) -> bool {
        dropped.canonical_type == added.canonical_type
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct LibSqlMigrationEmitter;

impl DialectSqlEmitter for LibSqlMigrationEmitter {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::LibSql
    }

    fn emit_step_sql(
        &self,
        _target_endpoint: &CompareEndpointIdentity,
        _target_schema_override: Option<&str>,
        item: &SchemaDiffItem,
        _pg_index_concurrently: bool,
    ) -> Result<Vec<EmittedMigrationSql>, EngineError> {
        Ok(vec![EmittedMigrationSql {
            sql: format!("-- LibSQL 迁移计划预览：{}", item.summary),
            summary: item.summary.clone(),
            requires_non_tx: false,
            risk_reason_extra: None,
            phase_override: None,
        }])
    }

    fn emit_prechecks(
        &self,
        _target_endpoint: &CompareEndpointIdentity,
        _target_schema_override: Option<&str>,
        _item: &SchemaDiffItem,
    ) -> Vec<PrecheckItem> {
        Vec::new()
    }

    fn transaction_notice(&self, _has_non_tx_steps: bool) -> String {
        "LibSQL 远端 Hrana 迁移请先备份并在 SQL 编辑器中分步验证。".to_owned()
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct LibSqlSqlDumpEmitter;

impl DialectSqlDumpEmitter for LibSqlSqlDumpEmitter {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::LibSql
    }

    fn wraps_table_data_in_tx(&self) -> bool {
        true
    }

    fn default_disable_foreign_key_checks(&self) -> bool {
        true
    }

    fn emit_file_header(&self, ctx: &SqlDumpHeaderContext, opts: &SqlExportOptions) -> String {
        let nl = opts.line_ending.as_str();
        format!(
            "-- TableRay SQL Export ({}){nl}-- Source: {}{nl}-- Generated At (UTC): {}{nl}{nl}",
            ctx.dialect_label, ctx.source_summary, ctx.generated_at_utc
        )
    }

    fn emit_session_prologue(&self, opts: &SqlExportOptions) -> String {
        let nl = opts.line_ending.as_str();
        let mut out = String::new();
        if opts.disable_foreign_key_checks {
            let _ = write!(out, "PRAGMA foreign_keys = OFF;{nl}");
        }
        if opts.wrap_in_transaction && opts.content != SqlDumpContent::StructureOnly {
            let _ = write!(out, "BEGIN TRANSACTION;{nl}");
        }
        out.push_str(nl);
        out
    }

    fn emit_table_ddl(
        &self,
        snapshot: &TableSchemaSnapshot,
        opts: &SqlExportOptions,
    ) -> Result<(String, Vec<UncoveredSchemaItem>), EngineError> {
        validate_sql_identifier(&snapshot.identity.object_name, "table")?;
        let nl = opts.line_ending.as_str();
        let mut ddl = String::new();
        if opts.include_drop_table {
            let _ = write!(
                ddl,
                "DROP TABLE IF EXISTS {};{nl}",
                quote_pg_ident(&snapshot.identity.object_name)
            );
        }
        if !snapshot.raw_ddl.trim().is_empty() {
            ddl.push_str(snapshot.raw_ddl.trim());
            if !snapshot.raw_ddl.trim().ends_with(';') {
                ddl.push(';');
            }
            ddl.push_str(nl);
        }
        ddl.push_str(nl);
        Ok((ddl, snapshot.uncovered_items.clone()))
    }

    fn format_typed_value_literal(
        &self,
        value: &TypedValue,
        _column: &ColumnMeta,
    ) -> Result<String, EngineError> {
        match value {
            TypedValue::Null => Ok("NULL".to_owned()),
            TypedValue::EmptyString => Ok("''".to_owned()),
            TypedValue::DbDefault => Ok("NULL".to_owned()),
            TypedValue::Int64(v) => Ok(v.to_string()),
            TypedValue::UInt64(v) => Ok(v.to_string()),
            TypedValue::Decimal { raw, .. } => Ok(raw.clone()),
            TypedValue::Text(s) | TypedValue::Temporal { raw: s, .. } => Ok(quote_sql_string(s)),
            TypedValue::Blob { bytes, .. }
            | TypedValue::Unknown {
                raw_bytes: bytes, ..
            } => Ok(format!("X'{}'", encode_hex_lower(bytes))),
            TypedValue::Unloaded { .. } => Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Stream,
                KnownEffect::None,
                false,
                "导出 SQL 时遇到未加载的大字段（Unloaded）。",
                "请关闭预览截断阈值后重试。",
            )),
        }
    }

    fn emit_insert_prefix(
        &self,
        target: &ObjectIdentity,
        columns: &[ColumnMeta],
        opts: &SqlExportOptions,
    ) -> Result<String, EngineError> {
        validate_sql_identifier(&target.object_name, "table")?;
        let verb = match opts.insert_style {
            SqlInsertStyle::InsertIgnore { .. } => "INSERT OR IGNORE INTO",
            SqlInsertStyle::SingleRow | SqlInsertStyle::Extended { .. } => "INSERT INTO",
        };
        let tbl = quote_pg_ident(&target.object_name);
        if opts.include_column_names {
            let cols: Vec<String> = columns.iter().map(|c| quote_pg_ident(&c.name)).collect();
            Ok(format!("{verb} {tbl} ({}) VALUES ", cols.join(", ")))
        } else {
            Ok(format!("{verb} {tbl} VALUES "))
        }
    }

    fn emit_insert_suffix(&self, _opts: &SqlExportOptions) -> &'static str {
        ";"
    }

    fn emit_table_post_data(
        &self,
        _snapshot: &TableSchemaSnapshot,
        _opts: &SqlExportOptions,
    ) -> String {
        String::new()
    }

    fn emit_session_epilogue(&self, opts: &SqlExportOptions) -> String {
        let nl = opts.line_ending.as_str();
        let mut out = String::new();
        if opts.wrap_in_transaction && opts.content != SqlDumpContent::StructureOnly {
            let _ = write!(out, "COMMIT;{nl}");
        }
        if opts.disable_foreign_key_checks {
            let _ = write!(out, "PRAGMA foreign_keys = ON;{nl}");
        }
        out
    }

    fn emit_copy_update_statement(
        &self,
        target: &ObjectIdentity,
        pk_columns: &[ColumnMeta],
        pk_values: &[TypedValue],
        columns: &[ColumnMeta],
        values: &[TypedValue],
    ) -> Result<String, EngineError> {
        validate_sql_identifier(&target.object_name, "table")?;
        let tbl = quote_pg_ident(&target.object_name);
        let mut sets = Vec::new();
        for (c, v) in columns.iter().zip(values.iter()) {
            if !pk_columns.iter().any(|pk| pk.name == c.name) {
                sets.push(format!(
                    "{} = {}",
                    quote_pg_ident(&c.name),
                    self.format_typed_value_literal(v, c)?
                ));
            }
        }
        let mut wheres = Vec::new();
        for (c, v) in pk_columns.iter().zip(pk_values.iter()) {
            wheres.push(format!(
                "{} = {}",
                quote_pg_ident(&c.name),
                self.format_typed_value_literal(v, c)?
            ));
        }
        Ok(format!(
            "UPDATE {tbl} SET {} WHERE {};",
            sets.join(", "),
            wheres.join(" AND ")
        ))
    }

    fn consistent_snapshot_begin_sql(&self) -> &'static [&'static str] {
        &[]
    }

    fn consistent_snapshot_end_sql(&self) -> &'static str {
        ""
    }
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
