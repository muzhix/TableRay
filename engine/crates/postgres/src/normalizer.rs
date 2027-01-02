use tableray_domain::{
    ColumnDefaultKind, ColumnSchemaSpec, CompareEndpointIdentity, DialectColumnMeta,
    DialectIndexMeta, DialectNormalizer, DialectSqlEmitter, DialectTableMeta, EmittedMigrationSql,
    EngineError, EngineKind, ErrorCategory, ExecutionPhase, IndexKind, IndexSchemaSpec,
    IndexSortDirection, KnownEffect, MigrationStepPhase, NormalizedColumnMeta,
    NormalizedColumnSpec, NormalizedDefaultKind, NormalizedIndexKeyPart, NormalizedIndexMeta,
    NormalizedIndexSpec, NormalizedTableMeta, NormalizedTableSpec, NormalizedTypeFamily,
    PrecheckItem, PrecheckSeverity, SchemaDiffAction, SchemaDiffItem, TableSchemaSnapshot,
    UncoveredSchemaItem, format_column_default_clause, quote_pg_ident, quote_sql_string,
    validate_dialect_token, validate_sql_identifier,
};

/// PostgreSQL 17 strongly-typed dialect normalizer (`plan-m5.md §3.2.2`).
#[derive(Debug, Default, Clone, Copy)]
pub struct PostgresNormalizer;

/// PostgreSQL 17 migration DDL & precheck SQL emitter (`plan-m5.md §3.4.1`).
#[derive(Debug, Default, Clone, Copy)]
pub struct PostgresMigrationEmitter;

impl DialectNormalizer for PostgresNormalizer {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::Postgres
    }

    fn normalize_table(&self, snapshot: &TableSchemaSnapshot) -> NormalizedTableSpec {
        let schema_name = snapshot.identity.schema.as_deref().unwrap_or("public");
        let table_meta = match &snapshot.table_meta {
            DialectTableMeta::Postgres {
                tablespace,
                relkind,
                has_rls,
                is_partitioned,
            } => NormalizedTableMeta::Postgres {
                tablespace: tablespace
                    .as_deref()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty()),
                relkind: relkind.clone(),
                has_rls: *has_rls,
                is_partitioned: *is_partitioned,
            },
            DialectTableMeta::MySql {
                engine,
                charset,
                collation,
                row_format,
                is_partitioned,
                ..
            } => NormalizedTableMeta::MySql {
                engine: engine.clone(),
                charset: charset.clone(),
                collation: collation.clone(),
                row_format: row_format.clone(),
                is_partitioned: *is_partitioned,
            },
            DialectTableMeta::Generic {
                storage_engine,
                summary,
            } => NormalizedTableMeta::Generic {
                storage_engine: storage_engine.clone(),
                summary: summary.clone(),
            },
        };

        let mut uncovered = snapshot.uncovered_items.clone();
        let mut columns = Vec::with_capacity(snapshot.columns.len());
        let mut pk_cols: Vec<String> = Vec::new();

        for col in &snapshot.columns {
            if col.is_primary_key {
                pk_cols.push(col.name.clone());
            }
            let (canonical_type, type_family, char_max_length) =
                normalize_pg_type(&col.data_type, schema_name);
            let default_value = normalize_pg_default(&col.default_value, schema_name);
            let (dialect_meta, is_generated) = match &col.dialect_meta {
                DialectColumnMeta::Postgres {
                    collation,
                    identity,
                    generation_expression,
                    storage,
                } => {
                    let is_gen = generation_expression.is_some();
                    if is_gen {
                        uncovered.push(UncoveredSchemaItem {
                            category: "generated_column".to_owned(),
                            name: format!(
                                "{}.{}.{}",
                                schema_name, snapshot.identity.object_name, col.name
                            ),
                            reason:
                                "生成列（GENERATED ALWAYS AS）在 1.0 不自动生成跨环境变更 DDL。"
                                    .to_owned(),
                        });
                    }
                    let norm_collation = collation
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"))
                        .map(ToOwned::to_owned);
                    let norm_identity = identity
                        .as_deref()
                        .map(|s| s.trim().to_ascii_uppercase())
                        .filter(|s| !s.is_empty());
                    (
                        NormalizedColumnMeta::Postgres {
                            collation: norm_collation,
                            identity: norm_identity,
                            generation_expression: generation_expression
                                .as_deref()
                                .map(|e| strip_pg_schema_prefix(e.trim(), schema_name)),
                            storage: storage.as_deref().map(|s| s.trim().to_ascii_lowercase()),
                        },
                        is_gen,
                    )
                }
                DialectColumnMeta::MySql {
                    charset,
                    collation,
                    auto_increment,
                    on_update_expression,
                    generation_expression,
                    generation_kind,
                    ..
                } => (
                    NormalizedColumnMeta::MySql {
                        charset: charset.clone(),
                        collation: collation.clone(),
                        auto_increment: *auto_increment,
                        on_update_expression: on_update_expression.clone(),
                        generation_expression: generation_expression.clone(),
                        generation_kind: generation_kind.clone(),
                    },
                    generation_expression.is_some() || generation_kind.is_some(),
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
            let (is_valid, partial_predicate, tablespace) = match &idx.dialect_meta {
                DialectIndexMeta::Postgres {
                    is_valid,
                    partial_predicate,
                    tablespace,
                } => (
                    *is_valid,
                    partial_predicate
                        .as_deref()
                        .map(|p| strip_pg_schema_prefix(p.trim(), schema_name)),
                    tablespace.clone(),
                ),
                DialectIndexMeta::MySql { .. } | DialectIndexMeta::Generic { .. } => {
                    (true, None, None)
                }
            };

            let (is_supported, unsupported_reason) = if idx.kind == IndexKind::Primary {
                (true, None)
            } else if partial_predicate.is_some() {
                (
                    false,
                    Some("部分索引（WHERE 谓词）在 1.0 不自动生成跨环境迁移 DDL。".to_owned()),
                )
            } else if has_expr {
                (
                    false,
                    Some("表达式索引在 1.0 不自动生成跨环境迁移 DDL。".to_owned()),
                )
            } else {
                (true, None)
            };

            // Collapse default NULLS ordering: ASC defaults to NULLS LAST, DESC defaults to NULLS FIRST.
            let key_parts = idx
                .key_parts
                .iter()
                .map(|kp| {
                    let norm_nulls = kp
                        .nulls_order
                        .as_deref()
                        .map(|s| s.trim().to_ascii_uppercase())
                        .and_then(|n| match (kp.direction, n.as_str()) {
                            (IndexSortDirection::Asc, "LAST") => None,
                            (IndexSortDirection::Desc, "FIRST") => None,
                            (_, other) => Some(other.to_owned()),
                        });
                    NormalizedIndexKeyPart {
                        ordinal: kp.ordinal,
                        column_name: kp.column_name.clone(),
                        expression: kp
                            .expression
                            .as_deref()
                            .map(|e| strip_pg_schema_prefix(e.trim(), schema_name)),
                        direction: kp.direction,
                        prefix_length: kp.prefix_length,
                        nulls_order: norm_nulls,
                    }
                })
                .collect();

            indexes.push(NormalizedIndexSpec {
                name: idx.name.clone(),
                kind: idx.kind,
                method: idx.method.trim().to_ascii_lowercase(),
                key_parts,
                include_columns: idx.include_columns.clone(),
                comment: normalize_comment(idx.comment.as_deref()),
                dialect_meta: NormalizedIndexMeta::Postgres {
                    is_valid,
                    partial_predicate,
                    tablespace,
                },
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
        matches!(
            (dropped.type_family, added.type_family),
            (NormalizedTypeFamily::Integer, NormalizedTypeFamily::Decimal)
                | (NormalizedTypeFamily::Decimal, NormalizedTypeFamily::Integer)
                | (NormalizedTypeFamily::Decimal, NormalizedTypeFamily::Float)
                | (NormalizedTypeFamily::Float, NormalizedTypeFamily::Decimal)
        )
    }
}

impl DialectSqlEmitter for PostgresMigrationEmitter {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::Postgres
    }

    fn emit_step_sql(
        &self,
        target_endpoint: &CompareEndpointIdentity,
        target_schema_override: Option<&str>,
        item: &SchemaDiffItem,
        pg_index_concurrently: bool,
    ) -> Result<Vec<EmittedMigrationSql>, EngineError> {
        let schema = resolve_pg_target_schema(target_endpoint, target_schema_override, item);
        validate_sql_identifier(schema, "schema")?;
        validate_sql_identifier(&item.table_name, "table")?;
        // Plan M5 §3.4.1: PG 17 DDL ALWAYS explicitly schema-qualifies `"target_schema"."table"`.
        let tbl = format!(
            "{}.{}",
            quote_pg_ident(schema),
            quote_pg_ident(&item.table_name)
        );

        match &item.action {
            SchemaDiffAction::CreateTable { desired_table } => {
                // Brand-new empty tables never benefit from CONCURRENTLY and shouldn't force non-tx.
                emit_pg_create_table_sql(schema, desired_table, false)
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
                ..
            } => {
                if !*comment_changed {
                    return Ok(Vec::new());
                }
                let sql = match desired_comment.as_deref().filter(|s| !s.is_empty()) {
                    Some(c) => format!("COMMENT ON TABLE {tbl} IS {}", quote_sql_string(c)),
                    None => format!("COMMENT ON TABLE {tbl} IS NULL"),
                };
                Ok(vec![EmittedMigrationSql {
                    sql,
                    summary: item.summary.clone(),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }])
            }
            SchemaDiffAction::AddColumn { desired_column, .. } => {
                validate_sql_identifier(&desired_column.name, "column")?;
                let col_def = format_pg_column_def(desired_column)?;
                let mut out = vec![EmittedMigrationSql {
                    sql: format!("ALTER TABLE {tbl} ADD COLUMN {col_def}"),
                    summary: item.summary.clone(),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }];
                if let Some(c) = desired_column.comment.as_deref().filter(|s| !s.is_empty()) {
                    out.push(EmittedMigrationSql {
                        sql: format!(
                            "COMMENT ON COLUMN {tbl}.{} IS {}",
                            quote_pg_ident(&desired_column.name),
                            quote_sql_string(c)
                        ),
                        summary: format!("设置列 \"{}\" 注释", desired_column.name),
                        requires_non_tx: false,
                        risk_reason_extra: None,
                        phase_override: None,
                    });
                }
                Ok(out)
            }
            SchemaDiffAction::DropColumn { target_column, .. } => {
                validate_sql_identifier(&target_column.name, "column")?;
                Ok(vec![EmittedMigrationSql {
                    sql: format!(
                        "ALTER TABLE {tbl} DROP COLUMN {}",
                        quote_pg_ident(&target_column.name)
                    ),
                    summary: item.summary.clone(),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }])
            }
            SchemaDiffAction::AlterColumn {
                desired_column,
                target_column,
                type_changed,
                nullable_changed,
                default_changed,
                comment_changed,
                charset_or_collation_changed,
                extra_changed,
                ..
            } => emit_pg_alter_column_steps(
                &tbl,
                desired_column,
                target_column,
                *type_changed,
                *nullable_changed,
                *default_changed,
                *comment_changed,
                *charset_or_collation_changed,
                *extra_changed,
            ),
            SchemaDiffAction::RenameColumn {
                old_name,
                new_name,
                desired_column,
                target_column,
                also_alters_definition,
                type_changed,
                nullable_changed,
                default_changed,
                comment_changed,
                charset_or_collation_changed,
                extra_changed,
                ..
            } => {
                validate_sql_identifier(old_name, "column")?;
                validate_sql_identifier(new_name, "column")?;
                let mut out = vec![EmittedMigrationSql {
                    sql: format!(
                        "ALTER TABLE {tbl} RENAME COLUMN {} TO {}",
                        quote_pg_ident(old_name),
                        quote_pg_ident(new_name)
                    ),
                    summary: format!("重命名列 \"{old_name}\" → \"{new_name}\""),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }];
                if *also_alters_definition {
                    let extra = emit_pg_alter_column_steps(
                        &tbl,
                        desired_column,
                        target_column,
                        *type_changed,
                        *nullable_changed,
                        *default_changed,
                        *comment_changed,
                        *charset_or_collation_changed,
                        *extra_changed,
                    )?;
                    out.extend(extra);
                }
                Ok(out)
            }
            SchemaDiffAction::AddIndex { desired_index, .. } => {
                emit_pg_add_index_sql(schema, &tbl, desired_index, pg_index_concurrently)
            }
            SchemaDiffAction::DropIndex { target_index, .. } => {
                validate_sql_identifier(&target_index.name, "index")?;
                Ok(vec![EmittedMigrationSql {
                    sql: format!(
                        "DROP INDEX {}.{}",
                        quote_pg_ident(schema),
                        quote_pg_ident(&target_index.name)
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
                let only_comment = desired_normalized.kind == target_normalized.kind
                    && desired_normalized.method == target_normalized.method
                    && desired_normalized.key_parts == target_normalized.key_parts
                    && desired_normalized.include_columns == target_normalized.include_columns
                    && desired_normalized.dialect_meta == target_normalized.dialect_meta
                    && desired_normalized.comment != target_normalized.comment;
                if only_comment {
                    let comment_sql =
                        match desired_index.comment.as_deref().filter(|s| !s.is_empty()) {
                            Some(c) => format!(
                                "COMMENT ON INDEX {}.{} IS {}",
                                quote_pg_ident(schema),
                                quote_pg_ident(&desired_index.name),
                                quote_sql_string(c)
                            ),
                            None => format!(
                                "COMMENT ON INDEX {}.{} IS NULL",
                                quote_pg_ident(schema),
                                quote_pg_ident(&desired_index.name)
                            ),
                        };
                    return Ok(vec![EmittedMigrationSql {
                        sql: comment_sql,
                        summary: item.summary.clone(),
                        requires_non_tx: false,
                        risk_reason_extra: None,
                        phase_override: Some(MigrationStepPhase::AlterTableMeta),
                    }]);
                }

                let mut out = vec![EmittedMigrationSql {
                    sql: format!(
                        "DROP INDEX {}.{}",
                        quote_pg_ident(schema),
                        quote_pg_ident(&target_index.name)
                    ),
                    summary: format!("移除旧索引 \"{}\" 以便重建", target_index.name),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: Some(MigrationStepPhase::DropIndex),
                }];
                let mut rebuilt =
                    emit_pg_add_index_sql(schema, &tbl, desired_index, pg_index_concurrently)?;
                for stmt in &mut rebuilt {
                    stmt.phase_override = Some(MigrationStepPhase::AddIndex);
                }
                out.extend(rebuilt);
                Ok(out)
            }
        }
    }

    fn emit_prechecks(
        &self,
        target_endpoint: &CompareEndpointIdentity,
        target_schema_override: Option<&str>,
        item: &SchemaDiffItem,
    ) -> Vec<PrecheckItem> {
        let schema = resolve_pg_target_schema(target_endpoint, target_schema_override, item);
        let tbl = format!(
            "{}.{}",
            quote_pg_ident(schema),
            quote_pg_ident(&item.table_name)
        );
        let schema_lit = quote_sql_string(schema);
        let tbl_lit = quote_sql_string(&item.table_name);
        let target_label = format!("{schema}.{}", item.table_name);
        let mut out = Vec::new();

        match &item.action {
            SchemaDiffAction::CreateTable { .. } => {
                out.push(PrecheckItem {
                    id: format!("precheck::{}::exists", item.diff_item_id),
                    title: format!("确认目标 Schema 尚未存在同名表 \"{target_label}\""),
                    target_table: target_label,
                    severity: PrecheckSeverity::Info,
                    sql: format!(
                        "SELECT c.relname FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = {schema_lit} AND c.relname = {tbl_lit};"
                    ),
                    expected_condition: "返回 0 行".to_owned(),
                });
            }
            SchemaDiffAction::AddColumn { desired_column, .. } => {
                let col_lit = quote_sql_string(&desired_column.name);
                out.push(PrecheckItem {
                    id: format!("precheck::{}::col_absent", item.diff_item_id),
                    title: format!(
                        "确认目标表 \"{target_label}\" 尚未存在同名列 \"{}\"",
                        desired_column.name
                    ),
                    target_table: target_label,
                    severity: PrecheckSeverity::Info,
                    sql: format!(
                        "SELECT a.attname FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid = a.attrelid JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = {schema_lit} AND c.relname = {tbl_lit} AND a.attname = {col_lit} AND NOT a.attisdropped;"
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
                let col_q = quote_pg_ident(&desired_column.name);
                if *nullable_changed && target_column.nullable && !desired_column.nullable {
                    out.push(PrecheckItem {
                        id: format!("precheck::{}::null_rows", item.diff_item_id),
                        title: format!(
                            "校验 \"{target_label}\".\"{}\" 是否存在 NULL 行（改为 NOT NULL 前必检）",
                            desired_column.name
                        ),
                        target_table: target_label.clone(),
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
                            "校验 \"{target_label}\".\"{}\" 是否存在超长数据（长度从 {old_len} 缩窄至 {new_len}）",
                            desired_column.name
                        ),
                        target_table: target_label,
                        severity: PrecheckSeverity::Critical,
                        sql: format!(
                            "SELECT COUNT(*) AS overflow_rows FROM {tbl} WHERE char_length({col_q}) > {new_len};"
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
                    .filter_map(|kp| kp.column_name.as_deref().map(quote_pg_ident))
                    .collect();
                if !cols.is_empty() {
                    let col_list = cols.join(", ");
                    out.push(PrecheckItem {
                        id: format!("precheck::{}::unique_dup", item.diff_item_id),
                        title: format!(
                            "校验 \"{target_label}\" 唯一索引 \"{}\" 是否存在重复键冲突",
                            desired_index.name
                        ),
                        target_table: target_label,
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
                        "确认 \"{target_label}\" 存在旧列 \"{old_name}\" 且未占用新列名 \"{new_name}\""
                    ),
                    target_table: target_label.clone(),
                    severity: PrecheckSeverity::Warning,
                    sql: format!(
                        "SELECT a.attname FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid = a.attrelid JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = {schema_lit} AND c.relname = {tbl_lit} AND a.attname IN ({old_lit}, {new_lit}) AND NOT a.attisdropped;"
                    ),
                    expected_condition: format!("仅返回 1 行 \"{old_name}\"（不含 \"{new_name}\"）"),
                });
                if *also_alters_definition {
                    let old_q = quote_pg_ident(old_name);
                    if *nullable_changed && target_column.nullable && !desired_column.nullable {
                        out.push(PrecheckItem {
                            id: format!("precheck::{}::null_rows", item.diff_item_id),
                            title: format!(
                                "校验 \"{target_label}\".\"{old_name}\" 是否存在 NULL 行（改名并改为 NOT NULL 前必检）"
                            ),
                            target_table: target_label.clone(),
                            severity: PrecheckSeverity::Critical,
                            sql: format!(
                                "SELECT COUNT(*) AS null_rows FROM {tbl} WHERE {old_q} IS NULL;"
                            ),
                            expected_condition: "null_rows = 0".to_owned(),
                        });
                    }
                    if let Some(new_len) = desired_normalized.char_max_length {
                        let narrowed = target_normalized
                            .char_max_length
                            .map_or(target_normalized.canonical_type == "text", |old_len| {
                                new_len < old_len
                            });
                        if narrowed {
                            out.push(PrecheckItem {
                                id: format!("precheck::{}::char_overflow", item.diff_item_id),
                                title: format!(
                                    "校验 \"{target_label}\".\"{old_name}\" 是否存在超长数据（改名后长度限制 {new_len}）"
                                ),
                                target_table: target_label,
                                severity: PrecheckSeverity::Critical,
                                sql: format!(
                                    "SELECT COUNT(*) AS overflow_rows FROM {tbl} WHERE char_length({old_q}) > {new_len};"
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
                        "确认待删除列 \"{target_label}\".\"{}\" 当前存在（高风险不可逆）",
                        target_column.name
                    ),
                    target_table: target_label,
                    severity: PrecheckSeverity::Warning,
                    sql: format!(
                        "SELECT a.attname FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid = a.attrelid JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = {schema_lit} AND c.relname = {tbl_lit} AND a.attname = {col_lit} AND NOT a.attisdropped;"
                    ),
                    expected_condition: format!("返回 1 行 \"{}\"", target_column.name),
                });
            }
            _ => {}
        }

        out
    }

    fn transaction_notice(&self, has_non_tx_steps: bool) -> String {
        if has_non_tx_steps {
            "PostgreSQL 17 本次计划包含 CREATE INDEX CONCURRENTLY 语句：该类语句不可在 BEGIN/COMMIT 事务块内执行，若失败可能遗留 INVALID 索引；其余常规 DDL 可按需手动放入事务块审阅执行。".to_owned()
        } else {
            "PostgreSQL 17 常规 DDL 支持事务回滚；本脚本未自动包裹 BEGIN/COMMIT，您可在维护窗口按需手动添加事务块并先执行预检查询。".to_owned()
        }
    }
}

fn resolve_pg_target_schema<'a>(
    target_endpoint: &'a CompareEndpointIdentity,
    target_schema_override: Option<&'a str>,
    item: &'a SchemaDiffItem,
) -> &'a str {
    target_schema_override
        .or(target_endpoint.schema.as_deref())
        .or(item.schema_name.as_deref())
        .unwrap_or("public")
}

fn emit_pg_create_table_sql(
    schema: &str,
    table: &TableSchemaSnapshot,
    pg_index_concurrently: bool,
) -> Result<Vec<EmittedMigrationSql>, EngineError> {
    validate_sql_identifier(schema, "schema")?;
    validate_sql_identifier(&table.identity.object_name, "table")?;
    let tbl = format!(
        "{}.{}",
        quote_pg_ident(schema),
        quote_pg_ident(&table.identity.object_name)
    );

    let mut cols_sorted = table.columns.clone();
    cols_sorted.sort_by_key(|c| c.ordinal);

    let mut defs = Vec::with_capacity(cols_sorted.len() + 1);
    let mut comment_steps: Vec<EmittedMigrationSql> = Vec::new();

    for col in &cols_sorted {
        validate_sql_identifier(&col.name, "column")?;
        defs.push(format!("  {}", format_pg_column_def(col)?));
        if let Some(c) = col.comment.as_deref().filter(|s| !s.is_empty()) {
            comment_steps.push(EmittedMigrationSql {
                sql: format!(
                    "COMMENT ON COLUMN {tbl}.{} IS {}",
                    quote_pg_ident(&col.name),
                    quote_sql_string(c)
                ),
                summary: format!("设置列 \"{}\" 注释", col.name),
                requires_non_tx: false,
                risk_reason_extra: None,
                phase_override: None,
            });
        }
    }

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
        let quoted: Vec<String> = pk_cols.iter().map(|c| quote_pg_ident(c)).collect();
        defs.push(format!("  PRIMARY KEY ({})", quoted.join(", ")));
    }

    let mut out = vec![EmittedMigrationSql {
        sql: format!("CREATE TABLE {tbl} (\n{}\n)", defs.join(",\n")),
        summary: format!(
            "新建表 \"{schema}.{}\"（{} 列）",
            table.identity.object_name,
            cols_sorted.len()
        ),
        requires_non_tx: false,
        risk_reason_extra: None,
        phase_override: None,
    }];

    if let Some(c) = table.comment.as_deref().filter(|s| !s.is_empty()) {
        out.push(EmittedMigrationSql {
            sql: format!("COMMENT ON TABLE {tbl} IS {}", quote_sql_string(c)),
            summary: format!("设置表 \"{schema}.{}\" 注释", table.identity.object_name),
            requires_non_tx: false,
            risk_reason_extra: None,
            phase_override: None,
        });
    }
    out.extend(comment_steps);

    let mut non_pk_indexes: Vec<&IndexSchemaSpec> = table
        .indexes
        .iter()
        .filter(|i| {
            matches!(i.kind, IndexKind::Regular | IndexKind::Unique)
                && i.key_parts.iter().all(|kp| kp.expression.is_none())
                && !matches!(
                    &i.dialect_meta,
                    DialectIndexMeta::Postgres {
                        partial_predicate: Some(_),
                        ..
                    }
                )
        })
        .collect();
    non_pk_indexes.sort_by(|a, b| a.name.cmp(&b.name));
    for idx in non_pk_indexes {
        out.extend(emit_pg_add_index_sql(
            schema,
            &tbl,
            idx,
            pg_index_concurrently,
        )?);
    }

    Ok(out)
}

fn format_pg_column_def(col: &ColumnSchemaSpec) -> Result<String, EngineError> {
    let data_type = col.data_type.trim();
    if data_type.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Syntax,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("列 \"{}\" 缺少数据类型定义。", col.name),
            "请检查快照元数据完整性。",
        ));
    }

    let mut sql = format!("{} {data_type}", quote_pg_ident(&col.name));
    let mut identity_clause: Option<&str> = None;
    let mut gen_expr: Option<&str> = None;
    if let DialectColumnMeta::Postgres {
        collation,
        identity,
        generation_expression,
        ..
    } = &col.dialect_meta
    {
        if let Some(co) = collation
            .as_deref()
            .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("default"))
        {
            sql.push_str(&format!(" COLLATE {}", quote_pg_ident(co.trim())));
        }
        identity_clause = identity.as_deref().filter(|s| !s.trim().is_empty());
        gen_expr = generation_expression
            .as_deref()
            .filter(|s| !s.trim().is_empty());
    }

    if let Some(expr) = gen_expr {
        sql.push_str(&format!(" GENERATED ALWAYS AS ({}) STORED", expr.trim()));
        if !col.nullable {
            sql.push_str(" NOT NULL");
        }
        return Ok(sql);
    }

    if !col.nullable {
        sql.push_str(" NOT NULL");
    }
    if let Some(id_mode) = identity_clause {
        if id_mode.eq_ignore_ascii_case("ALWAYS") {
            sql.push_str(" GENERATED ALWAYS AS IDENTITY");
        } else {
            sql.push_str(" GENERATED BY DEFAULT AS IDENTITY");
        }
    } else {
        sql.push_str(&format_column_default_clause(
            EngineKind::Postgres,
            data_type,
            &col.default_value,
        ));
    }
    Ok(sql)
}

#[allow(clippy::too_many_arguments)]
fn emit_pg_alter_column_steps(
    tbl: &str,
    desired_column: &ColumnSchemaSpec,
    target_column: &ColumnSchemaSpec,
    type_changed: bool,
    nullable_changed: bool,
    default_changed: bool,
    comment_changed: bool,
    charset_or_collation_changed: bool,
    extra_changed: bool,
) -> Result<Vec<EmittedMigrationSql>, EngineError> {
    validate_sql_identifier(&desired_column.name, "column")?;
    let col_q = quote_pg_ident(&desired_column.name);
    let data_type = desired_column.data_type.trim();
    let mut out = Vec::new();

    if type_changed || charset_or_collation_changed {
        let collate_clause =
            if let DialectColumnMeta::Postgres { collation, .. } = &desired_column.dialect_meta {
                collation
                    .as_deref()
                    .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("default"))
                    .map(|co| format!(" COLLATE {}", quote_pg_ident(co.trim())))
                    .unwrap_or_default()
            } else {
                String::new()
            };
        let summary = if type_changed && charset_or_collation_changed {
            format!("修改列 \"{}\" 类型与排序规则", desired_column.name)
        } else if charset_or_collation_changed {
            format!("修改列 \"{}\" 排序规则", desired_column.name)
        } else {
            format!("修改列 \"{}\" 数据类型为 {data_type}", desired_column.name)
        };
        out.push(EmittedMigrationSql {
            sql: format!("ALTER TABLE {tbl} ALTER COLUMN {col_q} TYPE {data_type}{collate_clause}"),
            summary,
            requires_non_tx: false,
            risk_reason_extra: None,
            phase_override: None,
        });
    }
    if nullable_changed {
        let clause = if desired_column.nullable {
            "DROP NOT NULL"
        } else {
            "SET NOT NULL"
        };
        out.push(EmittedMigrationSql {
            sql: format!("ALTER TABLE {tbl} ALTER COLUMN {col_q} {clause}"),
            summary: format!("修改列 \"{}\" 可空性（{clause}）", desired_column.name),
            requires_non_tx: false,
            risk_reason_extra: None,
            phase_override: None,
        });
    }
    if extra_changed {
        let target_id = match &target_column.dialect_meta {
            DialectColumnMeta::Postgres { identity, .. } => {
                identity.as_deref().filter(|s| !s.trim().is_empty())
            }
            _ => None,
        };
        let desired_id = match &desired_column.dialect_meta {
            DialectColumnMeta::Postgres { identity, .. } => {
                identity.as_deref().filter(|s| !s.trim().is_empty())
            }
            _ => None,
        };
        match (target_id, desired_id) {
            (None, Some(mode)) => {
                let id_kw = if mode.eq_ignore_ascii_case("ALWAYS") {
                    "ALWAYS"
                } else {
                    "BY DEFAULT"
                };
                out.push(EmittedMigrationSql {
                    sql: format!(
                        "ALTER TABLE {tbl} ALTER COLUMN {col_q} ADD GENERATED {id_kw} AS IDENTITY"
                    ),
                    summary: format!("为列 \"{}\" 添加 IDENTITY（{id_kw}）", desired_column.name),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                });
            }
            (Some(_), Some(mode)) => {
                let id_kw = if mode.eq_ignore_ascii_case("ALWAYS") {
                    "ALWAYS"
                } else {
                    "BY DEFAULT"
                };
                out.push(EmittedMigrationSql {
                    sql: format!("ALTER TABLE {tbl} ALTER COLUMN {col_q} SET GENERATED {id_kw}"),
                    summary: format!("修改列 \"{}\" IDENTITY 模式为 {id_kw}", desired_column.name),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                });
            }
            (Some(_), None) => {
                out.push(EmittedMigrationSql {
                    sql: format!("ALTER TABLE {tbl} ALTER COLUMN {col_q} DROP IDENTITY IF EXISTS"),
                    summary: format!("移除列 \"{}\" 的 IDENTITY 属性", desired_column.name),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                });
            }
            (None, None) => {}
        }
    }
    if default_changed {
        let sql = match &desired_column.default_value {
            ColumnDefaultKind::None => {
                format!("ALTER TABLE {tbl} ALTER COLUMN {col_q} DROP DEFAULT")
            }
            def => {
                let formatted = format_column_default_clause(EngineKind::Postgres, data_type, def);
                let val_expr = formatted.trim_start().trim_start_matches("DEFAULT ");
                format!("ALTER TABLE {tbl} ALTER COLUMN {col_q} SET DEFAULT {val_expr}")
            }
        };
        out.push(EmittedMigrationSql {
            sql,
            summary: format!("修改列 \"{}\" 默认值", desired_column.name),
            requires_non_tx: false,
            risk_reason_extra: None,
            phase_override: None,
        });
    }
    if comment_changed {
        let sql = match desired_column.comment.as_deref().filter(|s| !s.is_empty()) {
            Some(c) => format!("COMMENT ON COLUMN {tbl}.{col_q} IS {}", quote_sql_string(c)),
            None => format!("COMMENT ON COLUMN {tbl}.{col_q} IS NULL"),
        };
        out.push(EmittedMigrationSql {
            sql,
            summary: format!("更新列 \"{}\" 注释", desired_column.name),
            requires_non_tx: false,
            risk_reason_extra: None,
            phase_override: None,
        });
    }

    Ok(out)
}

fn emit_pg_add_index_sql(
    schema: &str,
    tbl: &str,
    idx: &IndexSchemaSpec,
    pg_index_concurrently: bool,
) -> Result<Vec<EmittedMigrationSql>, EngineError> {
    validate_sql_identifier(&idx.name, "index")?;
    let unique_kw = if idx.kind == IndexKind::Unique {
        "UNIQUE "
    } else {
        ""
    };
    let concurrently_kw = if pg_index_concurrently {
        "CONCURRENTLY "
    } else {
        ""
    };
    let method_clean = idx.method.trim().to_ascii_lowercase();
    let using_clause = if method_clean.is_empty() || method_clean == "btree" {
        String::new()
    } else {
        let tok = validate_dialect_token(&method_clean, "index method")?;
        format!(" USING {tok}")
    };

    let mut key_parts = Vec::with_capacity(idx.key_parts.len());
    for kp in &idx.key_parts {
        let Some(col) = kp.column_name.as_deref() else {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!(
                    "索引 \"{}\" 包含表达式键列，1.0 不支持自动生成迁移 DDL。",
                    idx.name
                ),
                "请手动审阅未覆盖清单中的表达式索引。",
            ));
        };
        validate_sql_identifier(col, "column")?;
        let mut s = quote_pg_ident(col);
        if kp.direction == IndexSortDirection::Desc {
            s.push_str(" DESC");
        }
        if let Some(nulls) = kp.nulls_order.as_deref() {
            let up = nulls.trim().to_ascii_uppercase();
            if up == "FIRST" && kp.direction == IndexSortDirection::Asc {
                s.push_str(" NULLS FIRST");
            } else if up == "LAST" && kp.direction == IndexSortDirection::Desc {
                s.push_str(" NULLS LAST");
            }
        }
        key_parts.push(s);
    }

    let mut sql = format!(
        "CREATE {unique_kw}INDEX {concurrently_kw}{} ON {tbl}{using_clause} ({})",
        quote_pg_ident(&idx.name),
        key_parts.join(", ")
    );
    if !idx.include_columns.is_empty() {
        let mut inc_quoted = Vec::with_capacity(idx.include_columns.len());
        for col in &idx.include_columns {
            validate_sql_identifier(col, "include column")?;
            inc_quoted.push(quote_pg_ident(col));
        }
        sql.push_str(&format!(" INCLUDE ({})", inc_quoted.join(", ")));
    }
    if let DialectIndexMeta::Postgres {
        tablespace: Some(ts),
        ..
    } = &idx.dialect_meta
    {
        let ts_trimmed = ts.trim();
        if !ts_trimmed.is_empty() && !ts_trimmed.eq_ignore_ascii_case("pg_default") {
            validate_sql_identifier(ts_trimmed, "tablespace")?;
            sql.push_str(&format!(" TABLESPACE {}", quote_pg_ident(ts_trimmed)));
        }
    }

    let mut out = vec![EmittedMigrationSql {
        sql,
        summary: format!("新增索引 \"{}\"", idx.name),
        requires_non_tx: pg_index_concurrently,
        risk_reason_extra: if pg_index_concurrently {
            Some("CONCURRENTLY 不可在事务块内执行，失败可能遗留 INVALID 索引。".to_owned())
        } else {
            None
        },
        phase_override: None,
    }];

    if let Some(c) = idx.comment.as_deref().filter(|s| !s.is_empty()) {
        out.push(EmittedMigrationSql {
            sql: format!(
                "COMMENT ON INDEX {}.{} IS {}",
                quote_pg_ident(schema),
                quote_pg_ident(&idx.name),
                quote_sql_string(c)
            ),
            summary: format!("设置索引 \"{}\" 注释", idx.name),
            requires_non_tx: false,
            risk_reason_extra: None,
            phase_override: None,
        });
    }

    Ok(out)
}

// ============================================================================
// PostgreSQL Normalization Helpers
// ============================================================================

fn normalize_comment(comment: Option<&str>) -> Option<String> {
    comment.filter(|s| !s.is_empty()).map(ToOwned::to_owned)
}

/// Strips redundant explicit schema qualification matching the table's own schema
/// (collapsing `search_path` differences such as `public.orders_id_seq` vs `orders_id_seq`),
/// without mutating ordinary string literal defaults like `'public.example.com'`.
pub(crate) fn strip_pg_schema_prefix(expr: &str, schema_name: &str) -> String {
    if schema_name.is_empty() {
        return expr.to_owned();
    }
    let quoted_prefix = format!("\"{schema_name}\".");
    let plain_prefix = format!("{schema_name}.");
    let bytes = expr.as_bytes();
    let mut out = String::with_capacity(expr.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'\'' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\'' {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            let literal = &expr[start..i];
            let after = expr[i..].trim_start();
            let is_regclass = after.len() >= 10 && after[..10].eq_ignore_ascii_case("::regclass");
            if is_regclass && literal.len() >= 2 {
                let inner = &literal[1..literal.len() - 1];
                let stripped = inner
                    .strip_prefix(&quoted_prefix)
                    .or_else(|| inner.strip_prefix(&plain_prefix))
                    .unwrap_or(inner);
                out.push('\'');
                out.push_str(stripped);
                out.push('\'');
            } else {
                out.push_str(literal);
            }
            continue;
        }

        if expr[i..].starts_with(&quoted_prefix) {
            i += quoted_prefix.len();
            continue;
        }
        let at_boundary =
            i == 0 || matches!(bytes[i - 1], b' ' | b'\t' | b'\n' | b'(' | b',' | b'=');
        if at_boundary && expr[i..].starts_with(&plain_prefix) {
            i += plain_prefix.len();
            continue;
        }
        let ch = expr[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn normalize_pg_default(def: &ColumnDefaultKind, schema_name: &str) -> NormalizedDefaultKind {
    match def {
        ColumnDefaultKind::None => NormalizedDefaultKind::None,
        ColumnDefaultKind::Null => NormalizedDefaultKind::Null,
        ColumnDefaultKind::Literal(val) => {
            let stripped = strip_pg_literal_cast(val.trim());
            let unquoted = unquote_single_quoted(stripped);
            NormalizedDefaultKind::Literal(unquoted)
        }
        ColumnDefaultKind::Expression(expr) => {
            let trimmed = strip_pg_schema_prefix(expr.trim(), schema_name);
            let collapsed = strip_pg_literal_cast(&trimmed);
            if collapsed.len() >= 2 && collapsed.starts_with('\'') && collapsed.ends_with('\'') {
                return NormalizedDefaultKind::Literal(unquote_single_quoted(collapsed));
            }
            if collapsed.parse::<f64>().is_ok() {
                return NormalizedDefaultKind::Literal(collapsed.to_owned());
            }
            let lower = collapsed.to_ascii_lowercase();
            if lower == "now()" || lower == "current_timestamp" {
                return NormalizedDefaultKind::Expression("CURRENT_TIMESTAMP".to_owned());
            }
            NormalizedDefaultKind::Expression(collapsed.to_owned())
        }
    }
}

fn strip_pg_literal_cast(s: &str) -> &str {
    // Handles `'foo'::character varying`, `'foo'::text`, `'foo'::bpchar`, `0::bigint`, `'0'::numeric`
    if let Some(idx) = s.rfind("::") {
        let lhs = s[..idx].trim();
        let rhs = s[idx + 2..].trim().to_ascii_lowercase();
        let is_redundant_string_cast = lhs.starts_with('\'')
            && lhs.ends_with('\'')
            && matches!(
                rhs.as_str(),
                "character varying" | "varchar" | "text" | "bpchar" | "character"
            );
        if is_redundant_string_cast {
            return lhs;
        }
        let is_numeric_cast = matches!(
            rhs.as_str(),
            "smallint"
                | "int2"
                | "integer"
                | "int4"
                | "bigint"
                | "int8"
                | "numeric"
                | "real"
                | "double precision"
        ) && (lhs.parse::<f64>().is_ok()
            || (lhs.len() >= 2
                && lhs.starts_with('\'')
                && lhs.ends_with('\'')
                && lhs[1..lhs.len() - 1].parse::<f64>().is_ok()));
        if is_numeric_cast {
            return lhs;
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

/// Normalizes a PostgreSQL 17 type string to `format_type()` canonical naming (`plan-m5.md §3.2.2`).
pub(crate) fn normalize_pg_type(
    raw: &str,
    schema_name: &str,
) -> (String, NormalizedTypeFamily, Option<u32>) {
    let cleaned = strip_pg_schema_prefix(raw.trim(), schema_name);
    let collapsed: String = cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();

    // Handle array suffix `[]`
    let (core, array_suffix) = if let Some(stripped) = collapsed.strip_suffix("[]") {
        (stripped.trim(), "[]")
    } else {
        (collapsed.as_str(), "")
    };

    // Extract optional `(params)`
    let (base, params, tail) = if let Some(open) = core.find('(') {
        if let Some(close) = core[open..].find(')') {
            let end = open + close + 1;
            let b = core[..open].trim();
            let p = core[open + 1..end - 1]
                .split(',')
                .map(str::trim)
                .collect::<Vec<_>>()
                .join(",");
            let t = core[end..].trim();
            (b, Some(p), t)
        } else {
            (core, None, "")
        }
    } else {
        (core, None, "")
    };

    let canonical_core = match (base, tail) {
        ("int" | "int4" | "integer" | "serial" | "serial4", "") => "integer".to_owned(),
        ("int8" | "bigint" | "bigserial" | "serial8", "") => "bigint".to_owned(),
        ("int2" | "smallint" | "smallserial" | "serial2", "") => "smallint".to_owned(),
        ("bool" | "boolean", "") => "boolean".to_owned(),
        ("float4" | "real", "") => "real".to_owned(),
        ("float8" | "double precision", "") => "double precision".to_owned(),
        ("varchar" | "character varying", "") => match &params {
            Some(p) => format!("character varying({p})"),
            None => "character varying".to_owned(),
        },
        ("char" | "bpchar" | "character", "") => match &params {
            Some(p) => format!("character({p})"),
            None => "character".to_owned(),
        },
        ("decimal" | "numeric", "") => match &params {
            Some(p) => format!("numeric({p})"),
            None => "numeric".to_owned(),
        },
        ("timestamptz", "") | ("timestamp", "with time zone") => match &params {
            Some(p) => format!("timestamp({p}) with time zone"),
            None => "timestamp with time zone".to_owned(),
        },
        ("timestamp", "") | ("timestamp", "without time zone") => match &params {
            Some(p) => format!("timestamp({p}) without time zone"),
            None => "timestamp without time zone".to_owned(),
        },
        ("timetz", "") | ("time", "with time zone") => match &params {
            Some(p) => format!("time({p}) with time zone"),
            None => "time with time zone".to_owned(),
        },
        ("time", "") | ("time", "without time zone") => match &params {
            Some(p) => format!("time({p}) without time zone"),
            None => "time without time zone".to_owned(),
        },
        _ => core.to_owned(),
    };

    let full_canonical = format!("{canonical_core}{array_suffix}");

    let char_max_length = if array_suffix.is_empty()
        && matches!(
            base,
            "varchar" | "character varying" | "char" | "bpchar" | "character"
        ) {
        params.as_deref().and_then(|p| p.parse::<u32>().ok())
    } else {
        None
    };

    let family = if !array_suffix.is_empty() {
        NormalizedTypeFamily::Other
    } else if matches!(canonical_core.as_str(), "smallint" | "integer" | "bigint") {
        NormalizedTypeFamily::Integer
    } else if canonical_core.starts_with("numeric") {
        NormalizedTypeFamily::Decimal
    } else if matches!(canonical_core.as_str(), "real" | "double precision") {
        NormalizedTypeFamily::Float
    } else if canonical_core == "boolean" {
        NormalizedTypeFamily::Boolean
    } else if canonical_core == "text"
        || canonical_core.starts_with("character varying")
        || canonical_core.starts_with("character")
    {
        NormalizedTypeFamily::String
    } else if canonical_core == "bytea" {
        NormalizedTypeFamily::Binary
    } else if canonical_core == "date"
        || canonical_core.starts_with("timestamp")
        || canonical_core.starts_with("time")
        || canonical_core == "interval"
    {
        NormalizedTypeFamily::DateTime
    } else if canonical_core == "json" || canonical_core == "jsonb" {
        NormalizedTypeFamily::Json
    } else if canonical_core == "uuid" {
        NormalizedTypeFamily::Uuid
    } else {
        NormalizedTypeFamily::Other
    };

    (full_canonical, family, char_max_length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::{ConnectionId, IndexKeyPart, ObjectIdentity, ObjectType};

    fn make_pg_col(
        name: &str,
        data_type: &str,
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
            dialect_meta: DialectColumnMeta::Postgres {
                collation: None,
                identity: None,
                generation_expression: None,
                storage: None,
            },
        }
    }

    #[test]
    fn normalizes_pg_aliases_search_path_and_default_nulls_order() {
        let normalizer = PostgresNormalizer;
        let id = ObjectIdentity {
            connection_id: ConnectionId("conn_pg".to_owned()),
            config_revision: 1,
            account_context: "postgres".to_owned(),
            database: "app".to_owned(),
            schema: Some("public".to_owned()),
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        };

        let snap_a = TableSchemaSnapshot {
            identity: id.clone(),
            engine_kind: EngineKind::Postgres,
            server_version: "17.2".to_owned(),
            snapshot_revision: 1,
            schema_digest: "a".to_owned(),
            captured_at: "2027-01-01T00:00:00Z".to_owned(),
            comment: None,
            columns: vec![
                make_pg_col(
                    "id",
                    "int8",
                    ColumnDefaultKind::Expression(
                        "nextval('public.orders_id_seq'::regclass)".to_owned(),
                    ),
                ),
                make_pg_col(
                    "status",
                    "varchar(32)",
                    ColumnDefaultKind::Expression("'pending'::character varying".to_owned()),
                ),
                make_pg_col(
                    "is_paid",
                    "bool",
                    ColumnDefaultKind::Literal("false".to_owned()),
                ),
                make_pg_col(
                    "amount",
                    "decimal(18,2)",
                    ColumnDefaultKind::Literal("0".to_owned()),
                ),
                make_pg_col(
                    "created_at",
                    "timestamptz",
                    ColumnDefaultKind::Expression("now()".to_owned()),
                ),
            ],
            indexes: vec![IndexSchemaSpec {
                name: "idx_orders_status".to_owned(),
                kind: IndexKind::Regular,
                method: "BTREE".to_owned(),
                key_parts: vec![IndexKeyPart {
                    ordinal: 0,
                    column_name: Some("status".to_owned()),
                    expression: None,
                    direction: IndexSortDirection::Asc,
                    prefix_length: None,
                    nulls_order: Some("LAST".to_owned()),
                }],
                include_columns: Vec::new(),
                comment: None,
                dialect_meta: DialectIndexMeta::Postgres {
                    is_valid: true,
                    partial_predicate: None,
                    tablespace: None,
                },
            }],
            foreign_keys: Vec::new(),
            check_constraints: Vec::new(),
            triggers: Vec::new(),
            table_meta: DialectTableMeta::Postgres {
                tablespace: None,
                relkind: "r".to_owned(),
                has_rls: false,
                is_partitioned: false,
            },
            raw_ddl: String::new(),
            uncovered_items: Vec::new(),
        };

        let snap_b = TableSchemaSnapshot {
            columns: vec![
                make_pg_col(
                    "id",
                    "bigint",
                    ColumnDefaultKind::Expression("nextval('orders_id_seq'::regclass)".to_owned()),
                ),
                make_pg_col(
                    "status",
                    "character varying(32)",
                    ColumnDefaultKind::Literal("pending".to_owned()),
                ),
                make_pg_col(
                    "is_paid",
                    "boolean",
                    ColumnDefaultKind::Literal("false".to_owned()),
                ),
                make_pg_col(
                    "amount",
                    "numeric(18,2)",
                    ColumnDefaultKind::Literal("0".to_owned()),
                ),
                make_pg_col(
                    "created_at",
                    "timestamp with time zone",
                    ColumnDefaultKind::Expression("CURRENT_TIMESTAMP".to_owned()),
                ),
            ],
            indexes: vec![IndexSchemaSpec {
                name: "idx_orders_status".to_owned(),
                kind: IndexKind::Regular,
                method: "btree".to_owned(),
                key_parts: vec![IndexKeyPart {
                    ordinal: 0,
                    column_name: Some("status".to_owned()),
                    expression: None,
                    direction: IndexSortDirection::Asc,
                    prefix_length: None,
                    nulls_order: None,
                }],
                include_columns: Vec::new(),
                comment: None,
                dialect_meta: DialectIndexMeta::Postgres {
                    is_valid: true,
                    partial_predicate: None,
                    tablespace: None,
                },
            }],
            ..snap_a.clone()
        };

        let norm_a = normalizer.normalize_table(&snap_a);
        let norm_b = normalizer.normalize_table(&snap_b);
        assert_eq!(norm_a.indexes, norm_b.indexes);
        for (a, b) in norm_a.columns.iter().zip(norm_b.columns.iter()) {
            assert_eq!(a.name, b.name);
            assert_eq!(a.canonical_type, b.canonical_type);
            assert_eq!(a.default_value, b.default_value);
            assert_eq!(a.type_family, b.type_family);
            assert_eq!(a.char_max_length, b.char_max_length);
        }
        assert_eq!(norm_a.columns[1].canonical_type, "character varying(32)");
        assert_eq!(norm_a.columns[1].char_max_length, Some(32));
        assert_eq!(
            norm_a.columns[1].default_value,
            NormalizedDefaultKind::Literal("pending".to_owned())
        );
    }

    #[test]
    fn pg_remediation_emits_collate_identity_generated_col_and_preserves_literal_prefix() {
        // E-13: `strip_pg_schema_prefix` must preserve ordinary string literal `'public.example.com'`
        // while stripping schema prefix in `nextval('public.orders_id_seq'::regclass)`.
        assert_eq!(
            strip_pg_schema_prefix("'public.example.com'", "public"),
            "'public.example.com'"
        );
        assert_eq!(
            strip_pg_schema_prefix("nextval('public.orders_id_seq'::regclass)", "public"),
            "nextval('orders_id_seq'::regclass)"
        );

        // E-06: `format_pg_column_def` preserves GENERATED ALWAYS AS (...) STORED.
        let gen_col = ColumnSchemaSpec {
            ordinal: 0,
            name: "full_name".to_owned(),
            data_type: "text".to_owned(),
            nullable: true,
            default_value: ColumnDefaultKind::None,
            is_primary_key: false,
            comment: None,
            dialect_meta: DialectColumnMeta::Postgres {
                collation: None,
                identity: None,
                generation_expression: Some("first_name || ' ' || last_name".to_owned()),
                storage: None,
            },
        };
        let gen_sql = format_pg_column_def(&gen_col).unwrap();
        assert!(gen_sql.contains("GENERATED ALWAYS AS (first_name || ' ' || last_name) STORED"));

        // E-02: `emit_pg_alter_column_steps` emits COLLATE and IDENTITY transitions instead of 0 SQL.
        let target_col = ColumnSchemaSpec {
            ordinal: 0,
            name: "seq_id".to_owned(),
            data_type: "bigint".to_owned(),
            nullable: false,
            default_value: ColumnDefaultKind::None,
            is_primary_key: false,
            comment: None,
            dialect_meta: DialectColumnMeta::Postgres {
                collation: None,
                identity: Some("BY DEFAULT".to_owned()),
                generation_expression: None,
                storage: None,
            },
        };
        let desired_col = ColumnSchemaSpec {
            dialect_meta: DialectColumnMeta::Postgres {
                collation: Some("C".to_owned()),
                identity: Some("ALWAYS".to_owned()),
                generation_expression: None,
                storage: None,
            },
            ..target_col.clone()
        };
        let steps = emit_pg_alter_column_steps(
            "\"public\".\"orders\"",
            &desired_col,
            &target_col,
            false,
            false,
            false,
            false,
            true,
            true,
        )
        .unwrap();
        assert_eq!(steps.len(), 2);
        assert!(steps[0].sql.contains("COLLATE \"C\""));
        assert!(steps[1].sql.contains("SET GENERATED ALWAYS"));
    }
}
