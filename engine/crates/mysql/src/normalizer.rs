use tableray_domain::{
    ColumnDefaultKind, ColumnSchemaSpec, CompareEndpointIdentity, DialectColumnMeta,
    DialectIndexMeta, DialectNormalizer, DialectSqlEmitter, DialectTableMeta, EmittedMigrationSql,
    EngineError, EngineKind, ErrorCategory, ExecutionPhase, IndexKind, IndexSchemaSpec,
    IndexSortDirection, KnownEffect, MigrationStepPhase, NormalizedColumnMeta,
    NormalizedColumnSpec, NormalizedDefaultKind, NormalizedIndexKeyPart, NormalizedIndexMeta,
    NormalizedIndexSpec, NormalizedTableMeta, NormalizedTableSpec, NormalizedTypeFamily,
    PrecheckItem, PrecheckSeverity, SchemaDiffAction, SchemaDiffItem, TableSchemaSnapshot,
    UncoveredSchemaItem, format_column_default_clause, quote_mysql_ident, quote_sql_string,
    validate_dialect_token, validate_sql_identifier,
};

/// MySQL 8.4 strongly-typed dialect normalizer (`plan-m5.md §3.2.1`).
#[derive(Debug, Default, Clone, Copy)]
pub struct MySqlNormalizer;

/// MySQL 8.4 migration DDL & precheck SQL emitter (`plan-m5.md §3.4.1`).
#[derive(Debug, Default, Clone, Copy)]
pub struct MySqlMigrationEmitter;

impl DialectNormalizer for MySqlNormalizer {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::MySql
    }

    fn normalize_table(&self, snapshot: &TableSchemaSnapshot) -> NormalizedTableSpec {
        let (table_charset, table_collation, table_meta) = match &snapshot.table_meta {
            DialectTableMeta::MySql {
                engine,
                charset,
                collation,
                row_format,
                is_partitioned,
                ..
            } => {
                let cs = charset.as_deref().map(normalize_mysql_charset);
                let co = collation.as_deref().map(normalize_mysql_collation);
                let meta = NormalizedTableMeta::MySql {
                    engine: engine
                        .as_deref()
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty()),
                    charset: cs.clone(),
                    collation: co.clone(),
                    row_format: row_format
                        .as_deref()
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty()),
                    is_partitioned: *is_partitioned,
                };
                (cs, co, meta)
            }
            DialectTableMeta::Postgres {
                tablespace,
                relkind,
                has_rls,
                is_partitioned,
            } => (
                None,
                None,
                NormalizedTableMeta::Postgres {
                    tablespace: tablespace.clone(),
                    relkind: relkind.clone(),
                    has_rls: *has_rls,
                    is_partitioned: *is_partitioned,
                },
            ),
            DialectTableMeta::Generic {
                storage_engine,
                summary,
            } => (
                None,
                None,
                NormalizedTableMeta::Generic {
                    storage_engine: storage_engine.clone(),
                    summary: summary.clone(),
                },
            ),
        };

        let mut uncovered = snapshot.uncovered_items.clone();
        let mut columns = Vec::with_capacity(snapshot.columns.len());
        let mut pk_cols: Vec<String> = Vec::new();

        for col in &snapshot.columns {
            if col.is_primary_key {
                pk_cols.push(col.name.clone());
            }
            let (canonical_type, type_family, char_max_length) =
                normalize_mysql_type(&col.data_type);
            let default_value = normalize_mysql_default(&col.default_value, &canonical_type);
            let (dialect_meta, is_generated) = match &col.dialect_meta {
                DialectColumnMeta::MySql {
                    charset,
                    collation,
                    auto_increment,
                    on_update_expression,
                    generation_expression,
                    generation_kind,
                    ..
                } => {
                    let norm_cs = charset.as_deref().map(normalize_mysql_charset);
                    let norm_co = collation.as_deref().map(normalize_mysql_collation);
                    // Collapse inherited charset/collation matching table default.
                    let (eff_cs, eff_co) = if norm_cs == table_charset && norm_co == table_collation
                    {
                        (None, None)
                    } else {
                        (
                            if norm_cs == table_charset {
                                None
                            } else {
                                norm_cs
                            },
                            if norm_co == table_collation {
                                None
                            } else {
                                norm_co
                            },
                        )
                    };
                    let is_gen = generation_expression.is_some() || generation_kind.is_some();
                    if is_gen {
                        uncovered.push(UncoveredSchemaItem {
                            category: "generated_column".to_owned(),
                            name: format!("{}.{}", snapshot.identity.object_name, col.name),
                            reason:
                                "生成列（GENERATED ALWAYS AS）在 1.0 不自动生成跨环境变更 DDL。"
                                    .to_owned(),
                        });
                    }
                    (
                        NormalizedColumnMeta::MySql {
                            charset: eff_cs,
                            collation: eff_co,
                            auto_increment: *auto_increment,
                            on_update_expression: on_update_expression
                                .as_deref()
                                .map(normalize_mysql_on_update),
                            generation_expression: generation_expression
                                .as_deref()
                                .map(normalize_mysql_expr),
                            generation_kind: generation_kind
                                .as_deref()
                                .map(|s| s.trim().to_ascii_uppercase()),
                        },
                        is_gen,
                    )
                }
                DialectColumnMeta::Postgres {
                    collation,
                    identity,
                    generation_expression,
                    storage,
                } => (
                    NormalizedColumnMeta::Postgres {
                        collation: collation.clone(),
                        identity: identity.clone(),
                        generation_expression: generation_expression.clone(),
                        storage: storage.clone(),
                    },
                    generation_expression.is_some(),
                ),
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
            };

            columns.push(NormalizedColumnSpec {
                ordinal: col.ordinal,
                name: col.name.clone(),
                canonical_type,
                raw_type: col.data_type.clone(),
                type_family,
                char_max_length,
                nullable: col.nullable,
                default_value,
                is_primary_key: col.is_primary_key,
                is_generated,
                comment: normalize_comment(col.comment.as_deref()),
                dialect_meta,
            });
        }

        // Extract exact primary key ordering from PRIMARY index when present.
        if let Some(pk_idx) = snapshot
            .indexes
            .iter()
            .find(|i| i.kind == IndexKind::Primary)
        {
            let ordered: Vec<String> = pk_idx
                .key_parts
                .iter()
                .filter_map(|kp| kp.column_name.clone())
                .collect();
            if !ordered.is_empty() {
                pk_cols = ordered;
            }
        }

        let mut indexes = Vec::with_capacity(snapshot.indexes.len());
        for idx in &snapshot.indexes {
            let has_expr = idx.key_parts.iter().any(|kp| kp.expression.is_some());
            let (is_supported, unsupported_reason) = if matches!(idx.kind, IndexKind::Primary) {
                (true, None)
            } else if matches!(idx.kind, IndexKind::Fulltext | IndexKind::Spatial) {
                (
                    false,
                    Some(format!(
                        "{:?} 索引在 1.0 不自动生成跨环境迁移 DDL。",
                        idx.kind
                    )),
                )
            } else if has_expr {
                (
                    false,
                    Some("表达式索引在 1.0 不自动生成跨环境迁移 DDL。".to_owned()),
                )
            } else {
                (true, None)
            };

            let key_parts = idx
                .key_parts
                .iter()
                .map(|kp| NormalizedIndexKeyPart {
                    ordinal: kp.ordinal,
                    column_name: kp.column_name.clone(),
                    expression: kp.expression.as_deref().map(normalize_mysql_expr),
                    direction: kp.direction,
                    prefix_length: kp.prefix_length,
                    nulls_order: None,
                })
                .collect();

            let dialect_meta = match &idx.dialect_meta {
                DialectIndexMeta::MySql { is_visible } => NormalizedIndexMeta::MySql {
                    is_visible: *is_visible,
                },
                DialectIndexMeta::Postgres {
                    is_valid,
                    partial_predicate,
                    tablespace,
                } => NormalizedIndexMeta::Postgres {
                    is_valid: *is_valid,
                    partial_predicate: partial_predicate.clone(),
                    tablespace: tablespace.clone(),
                },
                DialectIndexMeta::Generic {
                    is_unique,
                    partial_predicate,
                } => NormalizedIndexMeta::Generic {
                    is_unique: *is_unique,
                    partial_predicate: partial_predicate.clone(),
                },
            };

            indexes.push(NormalizedIndexSpec {
                name: idx.name.clone(),
                kind: idx.kind,
                method: idx.method.trim().to_ascii_lowercase(),
                key_parts,
                include_columns: idx.include_columns.clone(),
                comment: normalize_comment(idx.comment.as_deref()),
                dialect_meta,
                is_supported_for_migration: is_supported,
                unsupported_reason,
            });
        }

        NormalizedTableSpec {
            schema: snapshot.identity.schema.clone(),
            table_name: snapshot.identity.object_name.clone(),
            comment: normalize_comment(snapshot.comment.as_deref()),
            columns,
            indexes,
            primary_key_columns: pk_cols,
            foreign_keys: snapshot.foreign_keys.clone(),
            check_constraints: snapshot.check_constraints.clone(),
            triggers: snapshot.triggers.clone(),
            table_meta,
            uncovered_items: uncovered,
        }
    }

    fn are_columns_rename_compatible(
        &self,
        dropped: &NormalizedColumnSpec,
        added: &NormalizedColumnSpec,
    ) -> bool {
        if dropped.is_generated || added.is_generated {
            return false;
        }
        if dropped.canonical_type == added.canonical_type {
            return true;
        }
        if dropped.type_family == added.type_family
            && dropped.type_family != NormalizedTypeFamily::Other
        {
            return true;
        }
        // Allow numeric widening across integer/decimal/float families if desired,
        // but forbid cross-family matches like String <-> DateTime or Integer <-> String.
        matches!(
            (dropped.type_family, added.type_family),
            (NormalizedTypeFamily::Integer, NormalizedTypeFamily::Decimal)
                | (NormalizedTypeFamily::Decimal, NormalizedTypeFamily::Integer)
                | (NormalizedTypeFamily::Decimal, NormalizedTypeFamily::Float)
                | (NormalizedTypeFamily::Float, NormalizedTypeFamily::Decimal)
        )
    }
}

impl DialectSqlEmitter for MySqlMigrationEmitter {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::MySql
    }

    fn emit_step_sql(
        &self,
        _target_endpoint: &CompareEndpointIdentity,
        _target_schema_override: Option<&str>,
        item: &SchemaDiffItem,
        _pg_index_concurrently: bool,
    ) -> Result<Vec<EmittedMigrationSql>, EngineError> {
        validate_sql_identifier(&item.table_name, "table")?;
        // Plan M5 §3.4.1: MySQL 8.4 DDL uses unqualified table name so scripts replay cleanly
        // against temporary replica databases (header documents USE `target_db`).
        let tbl = quote_mysql_ident(&item.table_name);

        match &item.action {
            SchemaDiffAction::CreateTable { desired_table } => {
                let sql = emit_mysql_create_table_sql(desired_table)?;
                Ok(vec![EmittedMigrationSql {
                    sql,
                    summary: item.summary.clone(),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }])
            }
            SchemaDiffAction::DropTable { .. } => Ok(vec![EmittedMigrationSql {
                sql: format!("DROP TABLE {tbl}"),
                summary: item.summary.clone(),
                requires_non_tx: false,
                risk_reason_extra: None,
                phase_override: None,
            }]),
            SchemaDiffAction::AlterTableMeta {
                desired_comment,
                comment_changed,
                desired_engine,
                engine_changed,
                desired_charset,
                charset_changed,
                desired_collation,
                collation_changed,
                ..
            } => {
                let mut clauses = Vec::new();
                if *engine_changed
                    && let Some(eng) = desired_engine.as_deref().filter(|s| !s.trim().is_empty())
                {
                    let clean = validate_dialect_token(eng, "engine")?;
                    clauses.push(format!("ENGINE = {clean}"));
                }
                if *charset_changed
                    && let Some(cs) = desired_charset.as_deref().filter(|s| !s.trim().is_empty())
                {
                    let clean = validate_dialect_token(cs, "charset")?;
                    clauses.push(format!("DEFAULT CHARACTER SET = {clean}"));
                }
                if *collation_changed
                    && let Some(co) = desired_collation
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                {
                    let clean = validate_dialect_token(co, "collation")?;
                    clauses.push(format!("DEFAULT COLLATE = {clean}"));
                }
                if *comment_changed {
                    let c = desired_comment.as_deref().unwrap_or("");
                    clauses.push(format!("COMMENT = {}", quote_sql_string(c)));
                }
                if clauses.is_empty() {
                    return Ok(Vec::new());
                }
                Ok(vec![EmittedMigrationSql {
                    sql: format!("ALTER TABLE {tbl} {}", clauses.join(", ")),
                    summary: item.summary.clone(),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }])
            }
            SchemaDiffAction::AddColumn { desired_column, .. } => {
                validate_sql_identifier(&desired_column.name, "column")?;
                let col_def = format_mysql_column_def(desired_column)?;
                Ok(vec![EmittedMigrationSql {
                    sql: format!("ALTER TABLE {tbl} ADD COLUMN {col_def}"),
                    summary: item.summary.clone(),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }])
            }
            SchemaDiffAction::DropColumn { target_column, .. } => {
                validate_sql_identifier(&target_column.name, "column")?;
                Ok(vec![EmittedMigrationSql {
                    sql: format!(
                        "ALTER TABLE {tbl} DROP COLUMN {}",
                        quote_mysql_ident(&target_column.name)
                    ),
                    summary: item.summary.clone(),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }])
            }
            SchemaDiffAction::AlterColumn { desired_column, .. } => {
                validate_sql_identifier(&desired_column.name, "column")?;
                let col_def = format_mysql_column_def(desired_column)?;
                Ok(vec![EmittedMigrationSql {
                    sql: format!("ALTER TABLE {tbl} MODIFY COLUMN {col_def}"),
                    summary: item.summary.clone(),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }])
            }
            SchemaDiffAction::RenameColumn {
                old_name,
                new_name,
                desired_column,
                also_alters_definition,
                ..
            } => {
                validate_sql_identifier(old_name, "column")?;
                validate_sql_identifier(new_name, "column")?;
                let mut out = vec![EmittedMigrationSql {
                    sql: format!(
                        "ALTER TABLE {tbl} RENAME COLUMN {} TO {}",
                        quote_mysql_ident(old_name),
                        quote_mysql_ident(new_name)
                    ),
                    summary: format!("重命名列 `{old_name}` → `{new_name}`"),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }];
                if *also_alters_definition {
                    let col_def = format_mysql_column_def(desired_column)?;
                    out.push(EmittedMigrationSql {
                        sql: format!("ALTER TABLE {tbl} MODIFY COLUMN {col_def}"),
                        summary: format!("同步更新改名后列 `{new_name}` 的类型/约束定义"),
                        requires_non_tx: false,
                        risk_reason_extra: None,
                        phase_override: None,
                    });
                }
                Ok(out)
            }
            SchemaDiffAction::AddIndex { desired_index, .. } => {
                let sql = emit_mysql_add_index_sql(&tbl, desired_index)?;
                Ok(vec![EmittedMigrationSql {
                    sql,
                    summary: item.summary.clone(),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }])
            }
            SchemaDiffAction::DropIndex { target_index, .. } => {
                validate_sql_identifier(&target_index.name, "index")?;
                Ok(vec![EmittedMigrationSql {
                    sql: format!(
                        "ALTER TABLE {tbl} DROP INDEX {}",
                        quote_mysql_ident(&target_index.name)
                    ),
                    summary: item.summary.clone(),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }])
            }
            SchemaDiffAction::ModifyIndex {
                desired_index,
                target_index,
                desired_normalized,
                target_normalized,
            } => {
                validate_sql_identifier(&target_index.name, "index")?;
                let only_visibility = desired_normalized.kind == target_normalized.kind
                    && desired_normalized.method == target_normalized.method
                    && desired_normalized.key_parts == target_normalized.key_parts
                    && desired_normalized.include_columns == target_normalized.include_columns
                    && desired_normalized.comment == target_normalized.comment
                    && desired_normalized.dialect_meta != target_normalized.dialect_meta;
                if only_visibility
                    && let DialectIndexMeta::MySql { is_visible } = desired_index.dialect_meta
                {
                    let vis_kw = if is_visible { "VISIBLE" } else { "INVISIBLE" };
                    return Ok(vec![EmittedMigrationSql {
                        sql: format!(
                            "ALTER TABLE {tbl} ALTER INDEX {} {vis_kw}",
                            quote_mysql_ident(&desired_index.name)
                        ),
                        summary: format!("调整索引 `{}` 可见性为 {vis_kw}", desired_index.name),
                        requires_non_tx: false,
                        risk_reason_extra: None,
                        phase_override: Some(MigrationStepPhase::AlterTableMeta),
                    }]);
                }

                let drop_sql = format!(
                    "ALTER TABLE {tbl} DROP INDEX {}",
                    quote_mysql_ident(&target_index.name)
                );
                let add_sql = emit_mysql_add_index_sql(&tbl, desired_index)?;
                Ok(vec![
                    EmittedMigrationSql {
                        sql: drop_sql,
                        summary: format!("移除旧索引 `{}` 以便重建", target_index.name),
                        requires_non_tx: false,
                        risk_reason_extra: None,
                        phase_override: Some(MigrationStepPhase::DropIndex),
                    },
                    EmittedMigrationSql {
                        sql: add_sql,
                        summary: format!("按期望定义重建索引 `{}`", desired_index.name),
                        requires_non_tx: false,
                        risk_reason_extra: None,
                        phase_override: Some(MigrationStepPhase::AddIndex),
                    },
                ])
            }
        }
    }

    fn emit_prechecks(
        &self,
        _target_endpoint: &CompareEndpointIdentity,
        _target_schema_override: Option<&str>,
        item: &SchemaDiffItem,
    ) -> Vec<PrecheckItem> {
        let tbl = quote_mysql_ident(&item.table_name);
        let tbl_lit = quote_sql_string(&item.table_name);
        let mut out = Vec::new();

        match &item.action {
            SchemaDiffAction::CreateTable { .. } => {
                out.push(PrecheckItem {
                    id: format!("precheck::{}::exists", item.diff_item_id),
                    title: format!("确认目标库尚未存在同名表 `{}`", item.table_name),
                    target_table: item.table_name.clone(),
                    severity: PrecheckSeverity::Info,
                    sql: format!(
                        "SELECT TABLE_NAME FROM information_schema.TABLES WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = {tbl_lit};"
                    ),
                    expected_condition: "返回 0 行".to_owned(),
                });
            }
            SchemaDiffAction::AddColumn { desired_column, .. } => {
                let col_lit = quote_sql_string(&desired_column.name);
                out.push(PrecheckItem {
                    id: format!("precheck::{}::col_absent", item.diff_item_id),
                    title: format!(
                        "确认目标表 `{}` 尚未存在同名列 `{}`",
                        item.table_name, desired_column.name
                    ),
                    target_table: item.table_name.clone(),
                    severity: PrecheckSeverity::Info,
                    sql: format!(
                        "SELECT COLUMN_NAME FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = {tbl_lit} AND COLUMN_NAME = {col_lit};"
                    ),
                    expected_condition: "返回 0 行".to_owned(),
                });
            }
            SchemaDiffAction::AlterColumn {
                desired_column,
                target_column,
                desired_normalized,
                target_normalized,
                nullable_changed,
                ..
            } => {
                let col_q = quote_mysql_ident(&desired_column.name);
                if *nullable_changed && target_column.nullable && !desired_column.nullable {
                    out.push(PrecheckItem {
                        id: format!("precheck::{}::null_rows", item.diff_item_id),
                        title: format!(
                            "校验 `{}`.`{}` 是否存在 NULL 行（改为 NOT NULL 前必检）",
                            item.table_name, desired_column.name
                        ),
                        target_table: item.table_name.clone(),
                        severity: PrecheckSeverity::Critical,
                        sql: format!(
                            "SELECT COUNT(*) AS null_rows FROM {tbl} WHERE {col_q} IS NULL;"
                        ),
                        expected_condition: "null_rows = 0".to_owned(),
                    });
                }
                if let (Some(old_len), Some(new_len)) = (
                    target_normalized.char_max_length,
                    desired_normalized.char_max_length,
                ) && new_len < old_len
                {
                    out.push(PrecheckItem {
                        id: format!("precheck::{}::char_overflow", item.diff_item_id),
                        title: format!(
                            "校验 `{}`.`{}` 是否存在超长数据（长度从 {old_len} 缩窄至 {new_len}）",
                            item.table_name, desired_column.name
                        ),
                        target_table: item.table_name.clone(),
                        severity: PrecheckSeverity::Critical,
                        sql: format!(
                            "SELECT COUNT(*) AS overflow_rows FROM {tbl} WHERE CHAR_LENGTH({col_q}) > {new_len};"
                        ),
                        expected_condition: "overflow_rows = 0".to_owned(),
                    });
                }
            }
            SchemaDiffAction::AddIndex { desired_index, .. }
            | SchemaDiffAction::ModifyIndex { desired_index, .. }
                if desired_index.kind == IndexKind::Unique =>
            {
                let cols: Vec<String> = desired_index
                    .key_parts
                    .iter()
                    .filter_map(|kp| kp.column_name.as_deref().map(quote_mysql_ident))
                    .collect();
                if !cols.is_empty() {
                    let col_list = cols.join(", ");
                    out.push(PrecheckItem {
                        id: format!("precheck::{}::unique_dup", item.diff_item_id),
                        title: format!(
                            "校验 `{}` 唯一索引 `{}` 是否存在重复键冲突",
                            item.table_name, desired_index.name
                        ),
                        target_table: item.table_name.clone(),
                        severity: PrecheckSeverity::Critical,
                        sql: format!(
                            "SELECT {col_list}, COUNT(*) AS dup_cnt FROM {tbl} GROUP BY {col_list} HAVING COUNT(*) > 1 LIMIT 20;"
                        ),
                        expected_condition: "返回 0 行".to_owned(),
                    });
                }
            }
            SchemaDiffAction::RenameColumn {
                old_name,
                new_name,
                desired_column,
                target_column,
                desired_normalized,
                target_normalized,
                also_alters_definition,
                nullable_changed,
                ..
            } => {
                let old_lit = quote_sql_string(old_name);
                let new_lit = quote_sql_string(new_name);
                out.push(PrecheckItem {
                    id: format!("precheck::{}::rename_cols", item.diff_item_id),
                    title: format!(
                        "确认 `{}` 存在旧列 `{old_name}` 且未占用新列名 `{new_name}`",
                        item.table_name
                    ),
                    target_table: item.table_name.clone(),
                    severity: PrecheckSeverity::Warning,
                    sql: format!(
                        "SELECT COLUMN_NAME FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = {tbl_lit} AND COLUMN_NAME IN ({old_lit}, {new_lit});"
                    ),
                    expected_condition: format!("仅返回 1 行 `{old_name}`（不含 `{new_name}`）"),
                });
                if *also_alters_definition {
                    let old_q = quote_mysql_ident(old_name);
                    if *nullable_changed && target_column.nullable && !desired_column.nullable {
                        out.push(PrecheckItem {
                            id: format!("precheck::{}::null_rows", item.diff_item_id),
                            title: format!(
                                "校验 `{}`.`{old_name}` 是否存在 NULL 行（改名并改为 NOT NULL 前必检）",
                                item.table_name
                            ),
                            target_table: item.table_name.clone(),
                            severity: PrecheckSeverity::Critical,
                            sql: format!(
                                "SELECT COUNT(*) AS null_rows FROM {tbl} WHERE {old_q} IS NULL;"
                            ),
                            expected_condition: "null_rows = 0".to_owned(),
                        });
                    }
                    if let Some(new_len) = desired_normalized.char_max_length {
                        let narrowed = target_normalized.char_max_length.map_or(
                            matches!(
                                target_normalized.canonical_type.as_str(),
                                "text" | "mediumtext" | "longtext" | "tinytext"
                            ),
                            |old_len| new_len < old_len,
                        );
                        if narrowed {
                            out.push(PrecheckItem {
                                id: format!("precheck::{}::char_overflow", item.diff_item_id),
                                title: format!(
                                    "校验 `{}`.`{old_name}` 是否存在超长数据（改名后长度限制 {new_len}）",
                                    item.table_name
                                ),
                                target_table: item.table_name.clone(),
                                severity: PrecheckSeverity::Critical,
                                sql: format!(
                                    "SELECT COUNT(*) AS overflow_rows FROM {tbl} WHERE CHAR_LENGTH({old_q}) > {new_len};"
                                ),
                                expected_condition: "overflow_rows = 0".to_owned(),
                            });
                        }
                    }
                }
            }
            SchemaDiffAction::DropColumn { target_column, .. } => {
                let col_lit = quote_sql_string(&target_column.name);
                out.push(PrecheckItem {
                    id: format!("precheck::{}::drop_col_present", item.diff_item_id),
                    title: format!(
                        "确认待删除列 `{}`.`{}` 当前存在（高风险不可逆）",
                        item.table_name, target_column.name
                    ),
                    target_table: item.table_name.clone(),
                    severity: PrecheckSeverity::Warning,
                    sql: format!(
                        "SELECT COLUMN_NAME FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = {tbl_lit} AND COLUMN_NAME = {col_lit};"
                    ),
                    expected_condition: format!("返回 1 行 `{}`", target_column.name),
                });
            }
            _ => {}
        }

        out
    }

    fn transaction_notice(&self, _has_non_tx_steps: bool) -> String {
        "MySQL 8.4 DDL 会触发隐式提交且无法通过 ROLLBACK 回滚；本脚本未自动包裹事务块，请先执行预检查询并在维护窗口分步审阅执行。".to_owned()
    }
}

fn emit_mysql_create_table_sql(table: &TableSchemaSnapshot) -> Result<String, EngineError> {
    validate_sql_identifier(&table.identity.object_name, "table")?;
    let tbl = quote_mysql_ident(&table.identity.object_name);

    let mut defs: Vec<String> = Vec::with_capacity(table.columns.len() + 1);
    let mut cols_sorted = table.columns.clone();
    cols_sorted.sort_by_key(|c| c.ordinal);

    for col in &cols_sorted {
        validate_sql_identifier(&col.name, "column")?;
        defs.push(format!("  {}", format_mysql_column_def(col)?));
    }

    // Primary key definition
    let pk_cols: Vec<String> =
        if let Some(pk_idx) = table.indexes.iter().find(|i| i.kind == IndexKind::Primary) {
            pk_idx
                .key_parts
                .iter()
                .filter_map(|kp| kp.column_name.clone())
                .collect()
        } else {
            cols_sorted
                .iter()
                .filter(|c| c.is_primary_key)
                .map(|c| c.name.clone())
                .collect()
        };

    if !pk_cols.is_empty() {
        let quoted: Vec<String> = pk_cols.iter().map(|c| quote_mysql_ident(c)).collect();
        defs.push(format!("  PRIMARY KEY ({})", quoted.join(", ")));
    }

    // Include non-primary regular/unique indexes inline or as standalone CREATE?
    // Keeping regular/unique indexes inside CREATE TABLE ensures a single CreateTable step is complete.
    let mut non_pk_indexes: Vec<&IndexSchemaSpec> = table
        .indexes
        .iter()
        .filter(|i| {
            matches!(i.kind, IndexKind::Unique | IndexKind::Regular)
                && i.key_parts.iter().all(|kp| kp.expression.is_none())
        })
        .collect();
    non_pk_indexes.sort_by(|a, b| a.name.cmp(&b.name));
    for idx in non_pk_indexes {
        let kind_kw = if idx.kind == IndexKind::Unique {
            "UNIQUE KEY"
        } else {
            "KEY"
        };
        let parts = format_mysql_index_key_parts(idx)?;
        let mut clause = format!("  {kind_kw} {} ({parts})", quote_mysql_ident(&idx.name));
        let method = idx.method.trim().to_ascii_uppercase();
        if !method.is_empty() && method != "BTREE" {
            clause.push_str(&format!(" USING {method}"));
        }
        if let Some(comment) = idx.comment.as_deref().filter(|c| !c.is_empty()) {
            clause.push_str(&format!(" COMMENT {}", quote_sql_string(comment)));
        }
        if let DialectIndexMeta::MySql { is_visible: false } = idx.dialect_meta {
            clause.push_str(" INVISIBLE");
        }
        defs.push(clause);
    }

    let mut tail_parts: Vec<String> = Vec::new();
    if let DialectTableMeta::MySql {
        engine,
        charset,
        collation,
        ..
    } = &table.table_meta
    {
        if let Some(eng) = engine.as_deref().filter(|s| !s.trim().is_empty()) {
            let clean = validate_dialect_token(eng, "engine")?;
            tail_parts.push(format!("ENGINE={clean}"));
        }
        if let Some(cs) = charset.as_deref().filter(|s| !s.trim().is_empty()) {
            let clean = validate_dialect_token(cs, "charset")?;
            tail_parts.push(format!("DEFAULT CHARSET={clean}"));
        }
        if let Some(co) = collation.as_deref().filter(|s| !s.trim().is_empty()) {
            let clean = validate_dialect_token(co, "collation")?;
            tail_parts.push(format!("COLLATE={clean}"));
        }
    }
    if let Some(comment) = table.comment.as_deref().filter(|s| !s.is_empty()) {
        tail_parts.push(format!("COMMENT={}", quote_sql_string(comment)));
    }

    let tail = if tail_parts.is_empty() {
        String::new()
    } else {
        format!(" {}", tail_parts.join(" "))
    };
    Ok(format!(
        "CREATE TABLE {tbl} (\n{}\n){tail}",
        defs.join(",\n")
    ))
}

fn format_mysql_column_def(col: &ColumnSchemaSpec) -> Result<String, EngineError> {
    let data_type = col.data_type.trim();
    if data_type.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Syntax,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("列 `{}` 缺少数据类型定义。", col.name),
            "请检查快照元数据完整性。",
        ));
    }

    let mut sql = format!("{} {data_type}", quote_mysql_ident(&col.name));
    let mut is_auto_inc = false;
    let mut on_update: Option<&str> = None;
    let mut gen_expr: Option<&str> = None;
    let mut gen_kind: Option<&str> = None;

    if let DialectColumnMeta::MySql {
        charset,
        collation,
        auto_increment,
        on_update_expression,
        generation_expression,
        generation_kind,
        ..
    } = &col.dialect_meta
    {
        if let Some(cs) = charset.as_deref().filter(|s| !s.trim().is_empty()) {
            let clean = validate_dialect_token(cs, "charset")?;
            sql.push_str(&format!(" CHARACTER SET {clean}"));
        }
        if let Some(co) = collation.as_deref().filter(|s| !s.trim().is_empty()) {
            let clean = validate_dialect_token(co, "collation")?;
            sql.push_str(&format!(" COLLATE {clean}"));
        }
        is_auto_inc = *auto_increment;
        on_update = on_update_expression
            .as_deref()
            .filter(|s| !s.trim().is_empty());
        gen_expr = generation_expression
            .as_deref()
            .filter(|s| !s.trim().is_empty());
        gen_kind = generation_kind.as_deref().filter(|s| !s.trim().is_empty());
    }

    if let Some(expr) = gen_expr {
        let kind_kw = if gen_kind.is_some_and(|k| k.eq_ignore_ascii_case("STORED")) {
            "STORED"
        } else {
            "VIRTUAL"
        };
        sql.push_str(&format!(" GENERATED ALWAYS AS ({}) {kind_kw}", expr.trim()));
        sql.push_str(if col.nullable { " NULL" } else { " NOT NULL" });
        if let Some(comment) = col.comment.as_deref().filter(|s| !s.is_empty()) {
            sql.push_str(&format!(" COMMENT {}", quote_sql_string(comment)));
        }
        return Ok(sql);
    }

    sql.push_str(if col.nullable { " NULL" } else { " NOT NULL" });
    if is_auto_inc {
        sql.push_str(" AUTO_INCREMENT");
    } else {
        sql.push_str(&format_column_default_clause(
            EngineKind::MySql,
            data_type,
            &col.default_value,
        ));
    }
    if let Some(upd) = on_update {
        sql.push_str(&format!(" ON UPDATE {}", upd.trim()));
    }
    if let Some(comment) = col.comment.as_deref().filter(|s| !s.is_empty()) {
        sql.push_str(&format!(" COMMENT {}", quote_sql_string(comment)));
    }
    Ok(sql)
}

fn format_mysql_index_key_parts(idx: &IndexSchemaSpec) -> Result<String, EngineError> {
    let mut parts = Vec::with_capacity(idx.key_parts.len());
    for kp in &idx.key_parts {
        let Some(col) = kp.column_name.as_deref() else {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!(
                    "索引 `{}` 包含表达式键列，1.0 不支持自动生成迁移 DDL。",
                    idx.name
                ),
                "请手动审阅未覆盖清单中的表达式索引。",
            ));
        };
        validate_sql_identifier(col, "column")?;
        let mut part = quote_mysql_ident(col);
        if let Some(len) = kp.prefix_length.filter(|&l| l > 0) {
            part.push_str(&format!("({len})"));
        }
        if kp.direction == IndexSortDirection::Desc {
            part.push_str(" DESC");
        }
        parts.push(part);
    }
    Ok(parts.join(", "))
}

fn emit_mysql_add_index_sql(tbl: &str, idx: &IndexSchemaSpec) -> Result<String, EngineError> {
    validate_sql_identifier(&idx.name, "index")?;
    let kind_kw = match idx.kind {
        IndexKind::Unique => "UNIQUE INDEX",
        IndexKind::Regular | IndexKind::Primary => "INDEX",
        IndexKind::Fulltext | IndexKind::Spatial => {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!(
                    "索引 `{}` 为 {:?} 类型，1.0 不自动生成迁移 DDL。",
                    idx.name, idx.kind
                ),
                "请手动处理未覆盖清单中的全文/空间索引。",
            ));
        }
    };
    let parts = format_mysql_index_key_parts(idx)?;
    let mut sql = format!(
        "ALTER TABLE {tbl} ADD {kind_kw} {} ({parts})",
        quote_mysql_ident(&idx.name)
    );
    let method = idx.method.trim().to_ascii_uppercase();
    if !method.is_empty() && method != "BTREE" {
        sql.push_str(&format!(" USING {method}"));
    }
    if let Some(comment) = idx.comment.as_deref().filter(|c| !c.is_empty()) {
        sql.push_str(&format!(" COMMENT {}", quote_sql_string(comment)));
    }
    if let DialectIndexMeta::MySql { is_visible: false } = idx.dialect_meta {
        sql.push_str(" INVISIBLE");
    }
    Ok(sql)
}

// ============================================================================
// Normalization helpers
// ============================================================================

fn normalize_comment(comment: Option<&str>) -> Option<String> {
    comment.filter(|s| !s.is_empty()).map(ToOwned::to_owned)
}

fn normalize_mysql_charset(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    if lower == "utf8" {
        "utf8mb3".to_owned()
    } else {
        lower
    }
}

fn normalize_mysql_collation(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("utf8_") {
        format!("utf8mb3_{rest}")
    } else {
        lower
    }
}

fn normalize_mysql_expr(raw: &str) -> String {
    strip_outer_parens(raw.trim()).to_owned()
}

fn normalize_mysql_on_update(raw: &str) -> String {
    let trimmed = raw.trim();
    normalize_current_timestamp_expr(trimmed)
}

fn normalize_current_timestamp_expr(raw: &str) -> String {
    let collapsed = raw.trim();
    let lower = collapsed.to_ascii_lowercase();
    if lower == "current_timestamp" || lower == "current_timestamp()" || lower == "now()" {
        return "CURRENT_TIMESTAMP".to_owned();
    }
    if let Some(rest) = lower.strip_prefix("current_timestamp(")
        && let Some(inner) = rest.strip_suffix(')')
    {
        let p = inner.trim();
        if p.is_empty() || p == "0" {
            return "CURRENT_TIMESTAMP".to_owned();
        }
        return format!("CURRENT_TIMESTAMP({p})");
    }
    collapsed.to_owned()
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim();
        if trimmed.len() >= 2 && trimmed.starts_with('(') && trimmed.ends_with(')') {
            let inner = &trimmed[1..trimmed.len() - 1];
            if parens_balanced(inner) {
                s = inner;
                continue;
            }
        }
        return trimmed;
    }
}

fn parens_balanced(s: &str) -> bool {
    let mut depth = 0i32;
    let mut in_single = false;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => {
                if in_single && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                in_single = !in_single;
            }
            b'(' if !in_single => depth += 1,
            b')' if !in_single => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    depth == 0
}

fn normalize_mysql_default(def: &ColumnDefaultKind, canonical_type: &str) -> NormalizedDefaultKind {
    match def {
        ColumnDefaultKind::None => NormalizedDefaultKind::None,
        ColumnDefaultKind::Null => NormalizedDefaultKind::Null,
        ColumnDefaultKind::Literal(val) => {
            let cleaned = strip_mysql_introducer(strip_outer_parens(val.trim()));
            // Unquote single-quoted string literals into raw value for stable comparison.
            let unquoted = unquote_single_quoted(cleaned);
            if canonical_type.starts_with("tinyint(1)") {
                if unquoted.eq_ignore_ascii_case("true") {
                    return NormalizedDefaultKind::Literal("1".to_owned());
                }
                if unquoted.eq_ignore_ascii_case("false") {
                    return NormalizedDefaultKind::Literal("0".to_owned());
                }
            }
            NormalizedDefaultKind::Literal(unquoted)
        }
        ColumnDefaultKind::Expression(expr) => {
            let stripped = strip_mysql_introducer(strip_outer_parens(expr.trim()));
            let ct = normalize_current_timestamp_expr(stripped);
            NormalizedDefaultKind::Expression(ct)
        }
    }
}

fn strip_mysql_introducer(s: &str) -> &str {
    // e.g. `_utf8mb4'abc'` -> `'abc'`
    if let Some(rest) = s.strip_prefix('_')
        && let Some(quote_pos) = rest.find('\'')
    {
        let prefix = &rest[..quote_pos];
        if !prefix.is_empty()
            && prefix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return &rest[quote_pos..];
        }
    }
    s
}

fn unquote_single_quoted(s: &str) -> String {
    if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        s[1..s.len() - 1].replace("''", "'")
    } else {
        s.to_owned()
    }
}

/// Normalizes a MySQL 8.4 `COLUMN_TYPE` string into `(canonical_type, type_family, char_max_length)`.
pub(crate) fn normalize_mysql_type(raw: &str) -> (String, NormalizedTypeFamily, Option<u32>) {
    let collapsed: String = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();

    let trimmed_raw = raw.trim();
    // Preserve literal case inside ENUM(...) / SET(...) value lists while lowercasing type name & modifiers.
    if let Some(open) = trimmed_raw.find('(') {
        let base_lower = trimmed_raw[..open].trim().to_ascii_lowercase();
        if matches!(base_lower.as_str(), "enum" | "set")
            && let Some(close) = find_matching_paren_quote_aware(trimmed_raw, open)
        {
            let inner = &trimmed_raw[open + 1..close];
            return (
                format!("{base_lower}({inner})"),
                NormalizedTypeFamily::EnumOrSet,
                None,
            );
        }
    }

    if collapsed == "bool" || collapsed == "boolean" {
        return ("tinyint(1)".to_owned(), NormalizedTypeFamily::Boolean, None);
    }

    // Separate base type, optional `(params)`, and trailing modifiers (`unsigned`, `zerofill`).
    let (head, tail) = if let Some(paren_open) = collapsed.find('(') {
        if let Some(paren_close) = collapsed[paren_open..].find(')') {
            let end = paren_open + paren_close + 1;
            (&collapsed[..end], collapsed[end..].trim())
        } else {
            (collapsed.as_str(), "")
        }
    } else if let Some(sp) = collapsed.find(' ') {
        // Handle multi-word alias `double precision`
        if let Some(rest) = collapsed.strip_prefix("double precision") {
            ("double precision", rest.trim())
        } else {
            (&collapsed[..sp], collapsed[sp..].trim())
        }
    } else {
        (collapsed.as_str(), "")
    };

    let (base, params) = if let Some(idx) = head.find('(') {
        let b = head[..idx].trim();
        let p = head[idx + 1..head.len() - 1]
            .split(',')
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(",");
        (b, Some(p))
    } else {
        (head.trim(), None)
    };

    let mut modifiers: Vec<&str> = tail
        .split_whitespace()
        .filter(|m| matches!(*m, "unsigned" | "zerofill"))
        .collect();
    modifiers.sort_unstable();

    let canonical_base = match base {
        "integer" | "int4" => "int",
        "int8" => "bigint",
        "int2" => "smallint",
        "int1" => "tinyint",
        "int3" => "mediumint",
        "dec" | "numeric" | "fixed" => "decimal",
        "real" | "double precision" | "float8" => "double",
        "float4" => "float",
        other => other,
    };

    // Strip deprecated integer display widths EXCEPT `tinyint(1)`.
    let eff_params = match canonical_base {
        "bigint" | "int" | "mediumint" | "smallint" => None,
        "tinyint" => {
            if params.as_deref() == Some("1") && modifiers.is_empty() {
                Some("1".to_owned())
            } else {
                None
            }
        }
        "decimal" => match params {
            Some(p) if !p.contains(',') => Some(format!("{p},0")),
            Some(p) => Some(p),
            None => Some("10,0".to_owned()),
        },
        _ => params,
    };

    let mut out = canonical_base.to_owned();
    if let Some(ref p) = eff_params {
        out.push('(');
        out.push_str(p);
        out.push(')');
    }
    for m in &modifiers {
        out.push(' ');
        out.push_str(m);
    }

    let char_max_length = if matches!(canonical_base, "varchar" | "char") {
        eff_params.as_deref().and_then(|p| p.parse::<u32>().ok())
    } else {
        None
    };

    let family = match canonical_base {
        "tinyint" if eff_params.as_deref() == Some("1") && modifiers.is_empty() => {
            NormalizedTypeFamily::Boolean
        }
        "tinyint" | "smallint" | "mediumint" | "int" | "bigint" | "bit" | "year" => {
            NormalizedTypeFamily::Integer
        }
        "decimal" => NormalizedTypeFamily::Decimal,
        "float" | "double" => NormalizedTypeFamily::Float,
        "char" | "varchar" | "tinytext" | "text" | "mediumtext" | "longtext" => {
            NormalizedTypeFamily::String
        }
        "binary" | "varbinary" | "tinyblob" | "blob" | "mediumblob" | "longblob" => {
            NormalizedTypeFamily::Binary
        }
        "date" | "datetime" | "timestamp" | "time" => NormalizedTypeFamily::DateTime,
        "json" => NormalizedTypeFamily::Json,
        "enum" | "set" => NormalizedTypeFamily::EnumOrSet,
        _ => NormalizedTypeFamily::Other,
    };

    (out, family, char_max_length)
}

fn find_matching_paren_quote_aware(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut in_quote = false;
    let mut i = open_idx + 1;
    while i < bytes.len() {
        if in_quote {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if bytes[i] == b'\'' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                in_quote = false;
            }
        } else if bytes[i] == b'\'' {
            in_quote = true;
        } else if bytes[i] == b')' {
            return Some(i);
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::{ConnectionId, ObjectIdentity, ObjectType};

    fn make_col(
        name: &str,
        data_type: &str,
        charset: Option<&str>,
        collation: Option<&str>,
        default_value: ColumnDefaultKind,
    ) -> ColumnSchemaSpec {
        ColumnSchemaSpec {
            ordinal: 0,
            name: name.to_owned(),
            data_type: data_type.to_owned(),
            nullable: true,
            default_value,
            is_primary_key: false,
            comment: None,
            dialect_meta: DialectColumnMeta::MySql {
                charset: charset.map(ToOwned::to_owned),
                collation: collation.map(ToOwned::to_owned),
                auto_increment: false,
                on_update_expression: None,
                generation_expression: None,
                generation_kind: None,
                extra_raw: String::new(),
            },
        }
    }

    #[test]
    fn normalizes_mysql_display_widths_aliases_and_inherited_collations() {
        let normalizer = MySqlNormalizer;
        let id = ObjectIdentity {
            connection_id: ConnectionId("conn_1".to_owned()),
            config_revision: 1,
            account_context: "root".to_owned(),
            database: "app".to_owned(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        };

        let snap_a = TableSchemaSnapshot {
            identity: id.clone(),
            engine_kind: EngineKind::MySql,
            server_version: "8.4.4".to_owned(),
            snapshot_revision: 1,
            schema_digest: "aaa".to_owned(),
            captured_at: "2027-01-01T00:00:00Z".to_owned(),
            comment: None,
            columns: vec![
                make_col(
                    "id",
                    "BIGINT(20) UNSIGNED",
                    None,
                    None,
                    ColumnDefaultKind::None,
                ),
                make_col(
                    "cnt",
                    "INTEGER(11)",
                    None,
                    None,
                    ColumnDefaultKind::Literal("0".to_owned()),
                ),
                make_col(
                    "active",
                    "BOOLEAN",
                    None,
                    None,
                    ColumnDefaultKind::Literal("true".to_owned()),
                ),
                make_col(
                    "title",
                    "varchar(64)",
                    Some("utf8mb4"),
                    Some("utf8mb4_0900_ai_ci"),
                    ColumnDefaultKind::Literal("(_utf8mb4'hi')".to_owned()),
                ),
                make_col(
                    "created_at",
                    "datetime",
                    None,
                    None,
                    ColumnDefaultKind::Expression("current_timestamp()".to_owned()),
                ),
            ],
            indexes: Vec::new(),
            foreign_keys: Vec::new(),
            check_constraints: Vec::new(),
            triggers: Vec::new(),
            table_meta: DialectTableMeta::MySql {
                engine: Some("InnoDB".to_owned()),
                charset: Some("utf8mb4".to_owned()),
                collation: Some("utf8mb4_0900_ai_ci".to_owned()),
                row_format: Some("Dynamic".to_owned()),
                auto_increment: Some(42),
                is_partitioned: false,
            },
            raw_ddl: String::new(),
            uncovered_items: Vec::new(),
        };

        let snap_b = TableSchemaSnapshot {
            columns: vec![
                make_col("id", "bigint unsigned", None, None, ColumnDefaultKind::None),
                make_col(
                    "cnt",
                    "int",
                    None,
                    None,
                    ColumnDefaultKind::Literal("0".to_owned()),
                ),
                make_col(
                    "active",
                    "tinyint(1)",
                    None,
                    None,
                    ColumnDefaultKind::Literal("1".to_owned()),
                ),
                make_col(
                    "title",
                    "VARCHAR(64)",
                    None,
                    None,
                    ColumnDefaultKind::Literal("hi".to_owned()),
                ),
                make_col(
                    "created_at",
                    "DATETIME",
                    None,
                    None,
                    ColumnDefaultKind::Expression("CURRENT_TIMESTAMP".to_owned()),
                ),
            ],
            table_meta: DialectTableMeta::MySql {
                engine: Some("innodb".to_owned()),
                charset: Some("utf8mb4".to_owned()),
                collation: Some("utf8mb4_0900_ai_ci".to_owned()),
                row_format: Some("DYNAMIC".to_owned()),
                auto_increment: Some(999999),
                is_partitioned: false,
            },
            ..snap_a.clone()
        };

        let norm_a = normalizer.normalize_table(&snap_a);
        let norm_b = normalizer.normalize_table(&snap_b);
        assert_eq!(norm_a.table_meta, norm_b.table_meta);
        assert_eq!(norm_a.columns.len(), norm_b.columns.len());
        for (a, b) in norm_a.columns.iter().zip(norm_b.columns.iter()) {
            assert_eq!(a.name, b.name);
            assert_eq!(a.canonical_type, b.canonical_type);
            assert_eq!(a.type_family, b.type_family);
            assert_eq!(a.char_max_length, b.char_max_length);
            assert_eq!(a.nullable, b.nullable);
            assert_eq!(a.default_value, b.default_value);
            assert_eq!(a.dialect_meta, b.dialect_meta);
        }
        assert_eq!(norm_a.columns[0].canonical_type, "bigint unsigned");
        assert_eq!(norm_a.columns[1].canonical_type, "int");
        assert_eq!(norm_a.columns[2].canonical_type, "tinyint(1)");
        assert_eq!(norm_a.columns[3].char_max_length, Some(64));
        assert_eq!(
            norm_a.columns[4].default_value,
            NormalizedDefaultKind::Expression("CURRENT_TIMESTAMP".to_owned())
        );
    }

    #[test]
    fn rename_compatibility_rejects_cross_family_mismatch() {
        let normalizer = MySqlNormalizer;
        let id = ObjectIdentity {
            connection_id: ConnectionId("conn_1".to_owned()),
            config_revision: 1,
            account_context: "root".to_owned(),
            database: "app".to_owned(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        };
        let snap = TableSchemaSnapshot {
            identity: id,
            engine_kind: EngineKind::MySql,
            server_version: "8.4.4".to_owned(),
            snapshot_revision: 1,
            schema_digest: "d".to_owned(),
            captured_at: "2027-01-01T00:00:00Z".to_owned(),
            comment: None,
            columns: vec![
                make_col(
                    "old_name",
                    "varchar(64)",
                    None,
                    None,
                    ColumnDefaultKind::None,
                ),
                make_col(
                    "new_name",
                    "varchar(128)",
                    None,
                    None,
                    ColumnDefaultKind::None,
                ),
                make_col(
                    "created_at",
                    "datetime",
                    None,
                    None,
                    ColumnDefaultKind::None,
                ),
            ],
            indexes: Vec::new(),
            foreign_keys: Vec::new(),
            check_constraints: Vec::new(),
            triggers: Vec::new(),
            table_meta: DialectTableMeta::MySql {
                engine: Some("InnoDB".to_owned()),
                charset: Some("utf8mb4".to_owned()),
                collation: Some("utf8mb4_0900_ai_ci".to_owned()),
                row_format: None,
                auto_increment: None,
                is_partitioned: false,
            },
            raw_ddl: String::new(),
            uncovered_items: Vec::new(),
        };
        let norm = normalizer.normalize_table(&snap);
        assert!(normalizer.are_columns_rename_compatible(&norm.columns[0], &norm.columns[1]));
        assert!(!normalizer.are_columns_rename_compatible(&norm.columns[0], &norm.columns[2]));
    }

    #[test]
    fn mysql_remediation_preserves_enum_case_generated_cols_and_invisible_indexes() {
        // E-13: ENUM literal case must be preserved while base type is lowercased.
        let (norm_enum, family, _) = normalize_mysql_type("ENUM('Active','Inactive')");
        assert_eq!(norm_enum, "enum('Active','Inactive')");
        assert_eq!(family, NormalizedTypeFamily::EnumOrSet);
        let (norm_dec, _, _) = normalize_mysql_type("DECIMAL(10)");
        assert_eq!(norm_dec, "decimal(10,0)");

        // E-06: Generated column definition preserved in CreateTable / column formatter.
        let gen_col = ColumnSchemaSpec {
            ordinal: 0,
            name: "total_cents".to_owned(),
            data_type: "bigint".to_owned(),
            nullable: false,
            default_value: ColumnDefaultKind::None,
            is_primary_key: false,
            comment: None,
            dialect_meta: DialectColumnMeta::MySql {
                charset: None,
                collation: None,
                auto_increment: false,
                on_update_expression: None,
                generation_expression: Some("price * qty".to_owned()),
                generation_kind: Some("STORED".to_owned()),
                extra_raw: "STORED GENERATED".to_owned(),
            },
        };
        let col_sql = format_mysql_column_def(&gen_col).unwrap();
        assert!(col_sql.contains("GENERATED ALWAYS AS (price * qty) STORED"));
    }
}
