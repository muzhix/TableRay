use std::fmt::Write as _;

use tableray_domain::{
    ColumnDefaultKind, ColumnMeta, CompareEndpointIdentity, CompiledDdlSteps, CreateTableDraft,
    DdlPlanStep, DdlStepTargetKind, DialectColumnMeta, DialectDdlPlanner, DialectIndexMeta,
    DialectNormalizer, DialectSqlDumpEmitter, DialectSqlEmitter, DialectTableMeta,
    EmittedMigrationSql, EngineError, EngineFeatureFlags, EngineKind, ErrorCategory,
    ExecutionPhase, IndexKind, KnownEffect, NormalizedColumnMeta, NormalizedColumnSpec,
    NormalizedDefaultKind, NormalizedIndexKeyPart, NormalizedIndexMeta, NormalizedIndexSpec,
    NormalizedTableMeta, NormalizedTableSpec, NormalizedTypeFamily, ObjectIdentity, PrecheckItem,
    SchemaDiffItem, SchemaRiskLevel, ServerVersion, SqlDumpHeaderContext, SqlExportOptions,
    TableSchemaDraft, TableSchemaSnapshot, TypedValue, UncoveredSchemaItem,
    format_column_default_clause, quote_mysql_ident, quote_sql_string, validate_sql_identifier,
};

use crate::syntax::encode_hex_lower;

#[derive(Debug, Default, Clone, Copy)]
pub struct ClickHouseDdlPlanner;

impl DialectDdlPlanner for ClickHouseDdlPlanner {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::ClickHouse
    }

    fn supports_transactional_ddl(&self) -> bool {
        false
    }

    fn compile_alter_table_steps(
        &self,
        _snapshot: Option<&TableSchemaSnapshot>,
        draft: &TableSchemaDraft,
        _server_version: Option<&ServerVersion>,
        _features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError> {
        let db = if draft.target.database.trim().is_empty() {
            "default"
        } else {
            draft.target.database.as_str()
        };
        let tbl = format!(
            "{}.{}",
            quote_mysql_ident(db),
            quote_mysql_ident(&draft.target.object_name)
        );
        let mut steps = Vec::new();
        let mut idx = 0u32;

        for col in &draft.add_columns {
            validate_sql_identifier(&col.name, "column")?;
            let ty = if col.nullable && !col.data_type.starts_with("Nullable(") {
                format!("Nullable({})", col.data_type.trim())
            } else {
                col.data_type.trim().to_owned()
            };
            let def = format_column_default_clause(
                EngineKind::ClickHouse,
                &col.data_type,
                &col.default_value,
            );
            steps.push(DdlPlanStep {
                step_index: idx,
                target_kind: DdlStepTargetKind::AddColumn,
                target_name: col.name.clone(),
                summary: format!("新增列 {} ({ty})", col.name),
                sql: format!(
                    "ALTER TABLE {tbl} ADD COLUMN {} {ty}{def};",
                    quote_mysql_ident(&col.name)
                ),
                risk_level: SchemaRiskLevel::Medium,
                requires_confirmation: true,
                requires_non_tx: true,
                risk_reason: Some(
                    "ClickHouse 单表 DDL 在阶段二封顶为 PlanOnly，请审阅后执行。".to_owned(),
                ),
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
                    quote_mysql_ident(col_name)
                ),
                risk_level: SchemaRiskLevel::High,
                requires_confirmation: true,
                requires_non_tx: true,
                risk_reason: Some("删除列将永久移除列存数据块。".to_owned()),
            });
            idx += 1;
        }

        Ok(CompiledDdlSteps {
            steps,
            post_apply_target: draft.target.clone(),
            transaction_notice:
                "ClickHouse DDL 不支持事务回滚，阶段二单表设计器封顶为 PlanOnly（仅计划预览）。"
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
        let db = if draft.target.database.trim().is_empty() {
            "default"
        } else {
            draft.target.database.as_str()
        };
        let tbl = format!(
            "{}.{}",
            quote_mysql_ident(db),
            quote_mysql_ident(&draft.target.object_name)
        );
        let mut col_defs = Vec::with_capacity(draft.columns.len());
        let mut order_cols = Vec::new();
        for col in &draft.columns {
            validate_sql_identifier(&col.name, "column")?;
            if col.is_primary_key {
                order_cols.push(quote_mysql_ident(&col.name));
            }
            let ty = if col.nullable && !col.data_type.starts_with("Nullable(") {
                format!("Nullable({})", col.data_type.trim())
            } else {
                col.data_type.trim().to_owned()
            };
            col_defs.push(format!("{} {ty}", quote_mysql_ident(&col.name)));
        }
        let engine = draft
            .engine
            .as_deref()
            .filter(|e| !e.trim().is_empty())
            .unwrap_or("MergeTree()");
        let order_clause = if order_cols.is_empty() {
            "tuple()".to_owned()
        } else {
            format!("({})", order_cols.join(", "))
        };
        let sql = format!(
            "CREATE TABLE {tbl} (\n  {}\n) ENGINE = {engine}\nORDER BY {order_clause};",
            col_defs.join(",\n  ")
        );
        Ok(CompiledDdlSteps {
            steps: vec![DdlPlanStep {
                step_index: 0,
                target_kind: DdlStepTargetKind::CreateTable,
                target_name: draft.target.object_name.clone(),
                summary: format!("新建 ClickHouse 表 {}", draft.target.object_name),
                sql,
                risk_level: SchemaRiskLevel::Medium,
                requires_confirmation: true,
                requires_non_tx: true,
                risk_reason: Some(
                    "请确认 ENGINE 与 ORDER BY 排序键后在 SQL 编辑器执行。".to_owned(),
                ),
            }],
            post_apply_target: draft.target.clone(),
            transaction_notice: "ClickHouse 建表在阶段二仅生成计划预览（PlanOnly）。".to_owned(),
            warnings: Vec::new(),
        })
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ClickHouseNormalizer;

impl DialectNormalizer for ClickHouseNormalizer {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::ClickHouse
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
                storage_engine: Some("MergeTree".to_owned()),
                summary: None,
            },
        };
        let columns = snapshot
            .columns
            .iter()
            .map(|c| {
                let default_value = match &c.default_value {
                    ColumnDefaultKind::None => NormalizedDefaultKind::None,
                    ColumnDefaultKind::Null => NormalizedDefaultKind::Null,
                    ColumnDefaultKind::Literal(v) => NormalizedDefaultKind::Literal(v.clone()),
                    ColumnDefaultKind::Expression(v) => {
                        NormalizedDefaultKind::Expression(v.clone())
                    }
                };
                let (dialect_meta, is_generated) = match &c.dialect_meta {
                    DialectColumnMeta::Generic {
                        extra,
                        generation_expression,
                        generation_kind,
                    } => (
                        NormalizedColumnMeta::Generic {
                            extra: extra.clone(),
                            generation_expression: generation_expression.clone(),
                            generation_kind: generation_kind.clone(),
                        },
                        generation_expression.is_some() || generation_kind.is_some(),
                    ),
                    _ => (
                        NormalizedColumnMeta::Generic {
                            extra: None,
                            generation_expression: None,
                            generation_kind: None,
                        },
                        false,
                    ),
                };
                NormalizedColumnSpec {
                    ordinal: c.ordinal,
                    name: c.name.clone(),
                    canonical_type: c.data_type.clone(),
                    raw_type: c.data_type.clone(),
                    type_family: NormalizedTypeFamily::Other,
                    char_max_length: None,
                    nullable: c.nullable,
                    default_value,
                    is_primary_key: c.is_primary_key,
                    is_generated,
                    comment: c.comment.clone(),
                    dialect_meta,
                }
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
                unsupported_reason: Some("ClickHouse 不支持自动跨环境结构迁移。".to_owned()),
            })
            .collect();

        NormalizedTableSpec {
            schema: None,
            table_name: snapshot.identity.object_name.clone(),
            comment: snapshot.comment.clone(),
            columns,
            indexes,
            primary_key_columns: Vec::new(),
            foreign_keys: Vec::new(),
            check_constraints: Vec::new(),
            triggers: Vec::new(),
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
pub struct ClickHouseMigrationEmitter;

impl DialectSqlEmitter for ClickHouseMigrationEmitter {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::ClickHouse
    }

    fn emit_step_sql(
        &self,
        _target_endpoint: &CompareEndpointIdentity,
        _target_schema_override: Option<&str>,
        item: &SchemaDiffItem,
        _pg_index_concurrently: bool,
    ) -> Result<Vec<EmittedMigrationSql>, EngineError> {
        Ok(vec![EmittedMigrationSql {
            sql: format!("-- ClickHouse 分析型引擎不支持自动迁移：{}", item.summary),
            summary: item.summary.clone(),
            requires_non_tx: true,
            risk_reason_extra: Some("ClickHouse 跨环境比较在阶段二不可用。".to_owned()),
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
        "ClickHouse DDL 非事务性执行。".to_owned()
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ClickHouseSqlDumpEmitter;

impl DialectSqlDumpEmitter for ClickHouseSqlDumpEmitter {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::ClickHouse
    }

    fn wraps_table_data_in_tx(&self) -> bool {
        false
    }

    fn default_disable_foreign_key_checks(&self) -> bool {
        false
    }

    fn emit_file_header(&self, ctx: &SqlDumpHeaderContext, opts: &SqlExportOptions) -> String {
        let nl = opts.line_ending.as_str();
        format!(
            "-- TableRay SQL Export ({}){nl}-- Source: {}{nl}-- Generated At (UTC): {}{nl}{nl}",
            ctx.dialect_label, ctx.source_summary, ctx.generated_at_utc
        )
    }

    fn emit_session_prologue(&self, _opts: &SqlExportOptions) -> String {
        String::new()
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
                quote_mysql_ident(&snapshot.identity.object_name)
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
            TypedValue::DbDefault => Ok("DEFAULT".to_owned()),
            TypedValue::Int64(v) => Ok(v.to_string()),
            TypedValue::UInt64(v) => Ok(v.to_string()),
            TypedValue::Decimal { raw, .. } => Ok(raw.clone()),
            TypedValue::Text(s) => Ok(quote_sql_string(s)),
            TypedValue::Temporal { raw, .. } => Ok(quote_sql_string(raw)),
            TypedValue::Blob { bytes, .. }
            | TypedValue::Unknown {
                raw_bytes: bytes, ..
            } => Ok(format!("unhex('{}')", encode_hex_lower(bytes))),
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
        let tbl = quote_mysql_ident(&target.object_name);
        if opts.include_column_names {
            let cols: Vec<String> = columns.iter().map(|c| quote_mysql_ident(&c.name)).collect();
            Ok(format!("INSERT INTO {tbl} ({}) VALUES ", cols.join(", ")))
        } else {
            Ok(format!("INSERT INTO {tbl} VALUES "))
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

    fn emit_session_epilogue(&self, _opts: &SqlExportOptions) -> String {
        String::new()
    }

    fn emit_copy_update_statement(
        &self,
        _target: &ObjectIdentity,
        _pk_columns: &[ColumnMeta],
        _pk_values: &[TypedValue],
        _columns: &[ColumnMeta],
        _values: &[TypedValue],
    ) -> Result<String, EngineError> {
        Err(EngineError::new(
            ErrorCategory::Permission,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "ClickHouse 列存引擎不支持标准单行 SQL UPDATE（请改用 Copy As INSERT 或显式 ALTER TABLE ... UPDATE）。",
            "请改用 Copy As SQL INSERT。",
        ))
    }

    fn consistent_snapshot_begin_sql(&self) -> &'static [&'static str] {
        &[]
    }

    fn consistent_snapshot_end_sql(&self) -> &'static str {
        ""
    }
}
