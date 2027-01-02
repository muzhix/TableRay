use tableray_domain::{
    ColumnDefaultKind, CompareEndpointIdentity, DialectColumnMeta, DialectIndexMeta,
    DialectNormalizer, DialectSqlEmitter, DialectTableMeta, EmittedMigrationSql, EngineError,
    EngineKind, IndexKind, IndexSortDirection, NormalizedColumnMeta, NormalizedColumnSpec,
    NormalizedDefaultKind, NormalizedIndexKeyPart, NormalizedIndexMeta, NormalizedIndexSpec,
    NormalizedTableMeta, NormalizedTableSpec, NormalizedTypeFamily, PrecheckItem, SchemaDiffAction,
    SchemaDiffItem, TableSchemaSnapshot, format_column_default_clause, quote_pg_ident,
};

/// Pure SQLite schema normalizer (`ADR-0014`, `ME2-03`).
#[derive(Debug, Default, Clone, Copy)]
pub struct SqliteNormalizer;

impl DialectNormalizer for SqliteNormalizer {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::Sqlite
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
                storage_engine: Some("SQLite".to_owned()),
                summary: None,
            },
        };

        let mut pk_cols = Vec::new();
        let mut columns = Vec::with_capacity(snapshot.columns.len());
        for col in &snapshot.columns {
            if col.is_primary_key {
                pk_cols.push(col.name.clone());
            }
            let (canonical_type, type_family) = normalize_sqlite_type(&col.data_type);
            let default_value = match &col.default_value {
                ColumnDefaultKind::None => NormalizedDefaultKind::None,
                ColumnDefaultKind::Null => NormalizedDefaultKind::Null,
                ColumnDefaultKind::Literal(v) => {
                    NormalizedDefaultKind::Literal(v.trim().to_owned())
                }
                ColumnDefaultKind::Expression(v) => {
                    NormalizedDefaultKind::Expression(v.trim().to_owned())
                }
            };
            let (dialect_meta, is_generated) = match &col.dialect_meta {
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
            columns.push(NormalizedColumnSpec {
                ordinal: col.ordinal,
                name: col.name.clone(),
                canonical_type,
                raw_type: col.data_type.clone(),
                type_family,
                char_max_length: None,
                nullable: col.nullable,
                default_value,
                is_primary_key: col.is_primary_key,
                is_generated,
                comment: col.comment.clone(),
                dialect_meta,
            });
        }

        let indexes = snapshot
            .indexes
            .iter()
            .map(|idx| {
                let (is_unique, partial_predicate) = match &idx.dialect_meta {
                    DialectIndexMeta::Generic {
                        is_unique,
                        partial_predicate,
                    } => (*is_unique, partial_predicate.clone()),
                    _ => (
                        matches!(idx.kind, IndexKind::Primary | IndexKind::Unique),
                        None,
                    ),
                };
                let is_supported = partial_predicate.is_none()
                    && idx.key_parts.iter().all(|kp| kp.expression.is_none());
                NormalizedIndexSpec {
                    name: idx.name.clone(),
                    kind: idx.kind,
                    method: idx.method.to_ascii_lowercase(),
                    key_parts: idx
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
                    include_columns: idx.include_columns.clone(),
                    comment: idx.comment.clone(),
                    dialect_meta: NormalizedIndexMeta::Generic {
                        is_unique,
                        partial_predicate,
                    },
                    is_supported_for_migration: is_supported,
                    unsupported_reason: if is_supported {
                        None
                    } else {
                        Some("部分索引或表达式索引在阶段二仅记入未覆盖清单。".to_owned())
                    },
                }
            })
            .collect();

        NormalizedTableSpec {
            schema: None,
            table_name: snapshot.identity.object_name.clone(),
            comment: snapshot.comment.clone(),
            columns,
            indexes,
            primary_key_columns: pk_cols,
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
        dropped.type_family == added.type_family
    }
}

fn normalize_sqlite_type(raw: &str) -> (String, NormalizedTypeFamily) {
    let upper = raw.trim().to_ascii_uppercase();
    if upper.is_empty() {
        return ("ANY".to_owned(), NormalizedTypeFamily::Other);
    }
    if upper.contains("INT") {
        ("INTEGER".to_owned(), NormalizedTypeFamily::Integer)
    } else if upper.contains("CHAR") || upper.contains("CLOB") || upper.contains("TEXT") {
        ("TEXT".to_owned(), NormalizedTypeFamily::String)
    } else if upper.contains("BLOB") {
        ("BLOB".to_owned(), NormalizedTypeFamily::Binary)
    } else if upper.contains("REAL") || upper.contains("FLOA") || upper.contains("DOUB") {
        ("REAL".to_owned(), NormalizedTypeFamily::Float)
    } else if upper.contains("DEC") || upper.contains("NUM") {
        ("NUMERIC".to_owned(), NormalizedTypeFamily::Decimal)
    } else if upper.contains("BOOL") {
        ("BOOLEAN".to_owned(), NormalizedTypeFamily::Boolean)
    } else if upper.contains("DATE") || upper.contains("TIME") {
        (upper, NormalizedTypeFamily::DateTime)
    } else if upper.contains("JSON") {
        ("JSON".to_owned(), NormalizedTypeFamily::Json)
    } else {
        (upper, NormalizedTypeFamily::Other)
    }
}

/// Pure SQLite migration DDL emitter (`ADR-0014`, `ME2-03`).
#[derive(Debug, Default, Clone, Copy)]
pub struct SqliteMigrationEmitter;

impl DialectSqlEmitter for SqliteMigrationEmitter {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::Sqlite
    }

    fn emit_step_sql(
        &self,
        _target_endpoint: &CompareEndpointIdentity,
        _target_schema_override: Option<&str>,
        item: &SchemaDiffItem,
        _pg_index_concurrently: bool,
    ) -> Result<Vec<EmittedMigrationSql>, EngineError> {
        let tbl = quote_pg_ident(&item.table_name);
        let emitted = match &item.action {
            SchemaDiffAction::CreateTable { desired_table } => {
                let sql = if !desired_table.raw_ddl.trim().is_empty() {
                    let mut raw = desired_table.raw_ddl.trim().to_owned();
                    if !raw.ends_with(';') {
                        raw.push(';');
                    }
                    raw
                } else {
                    format!("-- 请补充表 {tbl} 的完整 CREATE TABLE 语句")
                };
                vec![EmittedMigrationSql {
                    sql,
                    summary: format!("创建表 {}", item.table_name),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }]
            }
            SchemaDiffAction::DropTable { .. } => vec![EmittedMigrationSql {
                sql: format!("DROP TABLE {tbl};"),
                summary: format!("删除表 {}", item.table_name),
                requires_non_tx: false,
                risk_reason_extra: None,
                phase_override: None,
            }],
            SchemaDiffAction::AddColumn { desired_column, .. } => {
                let mut sql = format!(
                    "ALTER TABLE {tbl} ADD COLUMN {} {}",
                    quote_pg_ident(&desired_column.name),
                    desired_column.data_type
                );
                if !desired_column.nullable {
                    sql.push_str(" NOT NULL");
                }
                sql.push_str(&format_column_default_clause(
                    EngineKind::Sqlite,
                    &desired_column.data_type,
                    &desired_column.default_value,
                ));
                sql.push(';');
                vec![EmittedMigrationSql {
                    sql,
                    summary: format!("新增列 {}.{}", item.table_name, desired_column.name),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }]
            }
            SchemaDiffAction::DropColumn { target_column, .. } => vec![EmittedMigrationSql {
                sql: format!(
                    "ALTER TABLE {tbl} DROP COLUMN {};",
                    quote_pg_ident(&target_column.name)
                ),
                summary: format!("删除列 {}.{}", item.table_name, target_column.name),
                requires_non_tx: false,
                risk_reason_extra: None,
                phase_override: None,
            }],
            SchemaDiffAction::RenameColumn {
                old_name, new_name, ..
            } => vec![EmittedMigrationSql {
                sql: format!(
                    "ALTER TABLE {tbl} RENAME COLUMN {} TO {};",
                    quote_pg_ident(old_name),
                    quote_pg_ident(new_name)
                ),
                summary: format!("重命名列 {}.{} → {}", item.table_name, old_name, new_name),
                requires_non_tx: false,
                risk_reason_extra: None,
                phase_override: None,
            }],
            SchemaDiffAction::AddIndex { desired_index, .. } => {
                let unique_kw = if desired_index.kind == IndexKind::Unique {
                    "UNIQUE "
                } else {
                    ""
                };
                let cols: Vec<String> = desired_index
                    .key_parts
                    .iter()
                    .filter_map(|kp| {
                        kp.column_name.as_deref().map(|c| {
                            let dir = match kp.direction {
                                IndexSortDirection::Asc => "",
                                IndexSortDirection::Desc => " DESC",
                            };
                            format!("{}{dir}", quote_pg_ident(c))
                        })
                    })
                    .collect();
                vec![EmittedMigrationSql {
                    sql: format!(
                        "CREATE {unique_kw}INDEX {} ON {tbl} ({});",
                        quote_pg_ident(&desired_index.name),
                        cols.join(", ")
                    ),
                    summary: format!("新增索引 {}", desired_index.name),
                    requires_non_tx: false,
                    risk_reason_extra: None,
                    phase_override: None,
                }]
            }
            SchemaDiffAction::DropIndex { target_index, .. } => vec![EmittedMigrationSql {
                sql: format!("DROP INDEX {};", quote_pg_ident(&target_index.name)),
                summary: format!("删除索引 {}", target_index.name),
                requires_non_tx: false,
                risk_reason_extra: None,
                phase_override: None,
            }],
            _ => vec![EmittedMigrationSql {
                sql: format!(
                    "-- SQLite 暂不支持原位执行此变更（{}），请按 12 步建新表流程手工迁移。",
                    item.summary
                ),
                summary: format!("人工审阅：{}", item.summary),
                requires_non_tx: true,
                risk_reason_extra: Some("SQLite 需 12 步表重建实现该结构变更。".to_owned()),
                phase_override: None,
            }],
        };
        Ok(emitted)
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
        "SQLite 支持事务性 DDL（BEGIN IMMEDIATE ... COMMIT）；涉及 12 步重建表的变更请先做好文件备份。"
            .to_owned()
    }
}
