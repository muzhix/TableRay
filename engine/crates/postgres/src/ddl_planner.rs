use std::collections::HashSet;

use tableray_domain::{
    ColumnDefaultKind, CompiledDdlSteps, CreateTableDraft, DdlPlanStep, DdlStepTargetKind,
    DialectDdlPlanner, DraftAddColumn, DraftAddIndex, DraftAlterColumn, EngineError,
    EngineFeatureFlags, EngineKind, ErrorCategory, ExecutionPhase, IndexKind, IndexSortDirection,
    KnownEffect, SchemaRiskLevel, ServerVersion, TableSchemaDraft, TableSchemaSnapshot,
    format_column_default_clause, quote_pg_ident, quote_sql_string, validate_sql_identifier,
};

/// Pure, I/O-free PostgreSQL single-table DDL compiler (`ADR-0014`).
#[derive(Debug, Default, Clone, Copy)]
pub struct PostgresDdlPlanner;

impl DialectDdlPlanner for PostgresDdlPlanner {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::Postgres
    }

    fn supports_transactional_ddl(&self) -> bool {
        true
    }

    fn compile_alter_table_steps(
        &self,
        _snapshot: Option<&TableSchemaSnapshot>,
        draft: &TableSchemaDraft,
        _server_version: Option<&ServerVersion>,
        features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError> {
        let schema = draft.target.schema.as_deref().unwrap_or("public");
        let tbl = qualified_table(schema, &draft.target.object_name);
        let mut steps: Vec<DdlPlanStep> = Vec::new();
        let mut warnings: Vec<String> = Vec::new();
        let mut step_index: u32 = 0;
        let mut post_apply_target = draft.target.clone();

        // 0. Table comment change
        if let Some(alter_tbl) = &draft.alter_table
            && alter_tbl.comment_changed
        {
            let (sql, summary) = match alter_tbl.comment.as_deref().filter(|c| !c.is_empty()) {
                Some(text) => (
                    format!("COMMENT ON TABLE {tbl} IS {}", quote_sql_string(text)),
                    "修改表注释".to_owned(),
                ),
                None => (
                    format!("COMMENT ON TABLE {tbl} IS NULL"),
                    "清空表注释".to_owned(),
                ),
            };
            steps.push(DdlPlanStep {
                step_index,
                target_kind: DdlStepTargetKind::AlterTable,
                target_name: draft.target.object_name.clone(),
                summary,
                sql,
                risk_level: SchemaRiskLevel::Low,
                requires_confirmation: false,
                requires_non_tx: false,
                risk_reason: None,
            });
            step_index += 1;
        }

        // 1. Add columns
        for col in &draft.add_columns {
            validate_sql_identifier(&col.name, "column")?;
            let data_type = col.data_type.trim();
            if data_type.is_empty() {
                return Err(EngineError::new(
                    ErrorCategory::Syntax,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("新增列 `{}` 缺少数据类型。", col.name),
                    "请为新增列填写有效的方言数据类型。",
                ));
            }
            if col.auto_increment_or_identity
                && features.is_some_and(|f| !f.supports_identity_columns)
            {
                warnings.push(format!(
                    "当前 PostgreSQL 版本不支持 GENERATED AS IDENTITY（列 `{}` 需 PG 10+）。",
                    col.name
                ));
            }

            let is_not_null_without_default = !col.nullable
                && matches!(col.default_value, ColumnDefaultKind::None)
                && !col.auto_increment_or_identity;
            let (risk, requires_confirmation, risk_reason) = if is_not_null_without_default {
                (
                    SchemaRiskLevel::Medium,
                    true,
                    Some(
                        "新增非空且无默认值的列在表内已有数据时可能执行失败，请核对后确认执行。"
                            .to_owned(),
                    ),
                )
            } else {
                (SchemaRiskLevel::Low, false, None)
            };

            let sql_list = emit_add_column_sql(&tbl, col);
            for (sub_idx, sql) in sql_list.into_iter().enumerate() {
                let summary = if sub_idx == 0 {
                    format!("新增列 {} ({})", col.name, data_type)
                } else {
                    format!("设置列 {} 注释", col.name)
                };
                steps.push(DdlPlanStep {
                    step_index,
                    target_kind: DdlStepTargetKind::AddColumn,
                    target_name: col.name.clone(),
                    summary,
                    sql,
                    risk_level: risk,
                    requires_confirmation,
                    requires_non_tx: false,
                    risk_reason: risk_reason.clone(),
                });
                step_index += 1;
            }
        }

        // 2. Alter columns
        for col in &draft.alter_columns {
            validate_sql_identifier(&col.original_name, "column")?;
            validate_sql_identifier(&col.new_name, "column")?;
            let data_type = col.data_type.trim();
            if data_type.is_empty() {
                return Err(EngineError::new(
                    ErrorCategory::Syntax,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("修改列 `{}` 缺少数据类型。", col.original_name),
                    "请为修改列填写有效的方言数据类型。",
                ));
            }
            if col.is_generated_column {
                warnings.push(format!(
                    "列 `{}` 为生成列（GENERATED），在线修改可能被数据库拒绝或丢失生成表达式，请仔细核对后再确认执行。",
                    col.original_name
                ));
            }

            let (risk, requires_confirmation, risk_reason) = classify_alter_column_risk(col);
            let sql_list = emit_alter_column_sql(&tbl, col);
            for sql in sql_list {
                steps.push(DdlPlanStep {
                    step_index,
                    target_kind: DdlStepTargetKind::AlterColumn,
                    target_name: col.original_name.clone(),
                    summary: summarize_alter_column(col, data_type),
                    sql,
                    risk_level: risk,
                    requires_confirmation,
                    requires_non_tx: false,
                    risk_reason: risk_reason.clone(),
                });
                step_index += 1;
            }
        }

        // 3. Drop columns
        for col_name in &draft.drop_columns {
            validate_sql_identifier(col_name, "column")?;
            steps.push(DdlPlanStep {
                step_index,
                target_kind: DdlStepTargetKind::DropColumn,
                target_name: col_name.clone(),
                summary: format!("删除列 {col_name}"),
                sql: format!("ALTER TABLE {tbl} DROP COLUMN {}", quote_pg_ident(col_name)),
                risk_level: SchemaRiskLevel::High,
                requires_confirmation: true,
                requires_non_tx: false,
                risk_reason: Some(
                    "删除列属于不可逆高风险变更，列内数据将被永久移除，请核对后确认执行。"
                        .to_owned(),
                ),
            });
            step_index += 1;
        }

        // 4. Add indexes
        for idx in &draft.add_indexes {
            validate_sql_identifier(&idx.name, "index")?;
            if idx.key_parts.is_empty() {
                return Err(EngineError::new(
                    ErrorCategory::Syntax,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("新增索引 `{}` 至少需要选择 1 个索引列。", idx.name),
                    "请为新增索引选择至少一列。",
                ));
            }
            for kp in &idx.key_parts {
                validate_sql_identifier(&kp.column_name, "column")?;
            }

            let method_upper = idx.method.trim().to_ascii_uppercase();
            let is_standard_method = method_upper.is_empty() || method_upper == "BTREE";
            let is_standard_kind = matches!(idx.kind, IndexKind::Regular);
            let is_low_risk = is_standard_kind && is_standard_method && !idx.concurrently;
            let requires_non_tx = idx.concurrently;

            let (risk, requires_confirmation, risk_reason) = if is_low_risk {
                (SchemaRiskLevel::Low, false, None)
            } else if requires_non_tx {
                warnings.push(format!(
                    "索引 {} 使用 CONCURRENTLY：将在事务外独立构建，若失败可能遗留 INVALID 索引。",
                    idx.name
                ));
                (
                    SchemaRiskLevel::Medium,
                    true,
                    Some(
                        "CONCURRENTLY 索引将在事务外独立执行，构建失败不会自动回滚且可能遗留 INVALID 索引。"
                            .to_owned(),
                    ),
                )
            } else if idx.kind == IndexKind::Unique {
                (
                    SchemaRiskLevel::Medium,
                    true,
                    Some("新增唯一索引会校验存量数据唯一性，存在重复值时将执行失败。".to_owned()),
                )
            } else {
                (
                    SchemaRiskLevel::Medium,
                    true,
                    Some(
                        "非常规索引类型或算法（如 FULLTEXT / SPATIAL / GIN / GiST）可能消耗较多构建时间与锁资源。"
                            .to_owned(),
                    ),
                )
            };

            let sql_list = emit_add_index_sql(&tbl, schema, idx);
            for (sub_idx, sql) in sql_list.into_iter().enumerate() {
                let summary = if sub_idx == 0 {
                    format!("新增索引 {}", idx.name)
                } else {
                    format!("设置索引 {} 注释", idx.name)
                };
                steps.push(DdlPlanStep {
                    step_index,
                    target_kind: DdlStepTargetKind::AddIndex,
                    target_name: idx.name.clone(),
                    summary,
                    sql,
                    risk_level: risk,
                    requires_confirmation,
                    requires_non_tx: sub_idx == 0 && requires_non_tx,
                    risk_reason: risk_reason.clone(),
                });
                step_index += 1;
            }
        }

        // 5. Drop indexes
        for idx_name in &draft.drop_indexes {
            validate_sql_identifier(idx_name, "index")?;
            steps.push(DdlPlanStep {
                step_index,
                target_kind: DdlStepTargetKind::DropIndex,
                target_name: idx_name.clone(),
                summary: format!("删除索引 {idx_name}"),
                sql: format!(
                    "DROP INDEX {}.{}",
                    quote_pg_ident(schema),
                    quote_pg_ident(idx_name)
                ),
                risk_level: SchemaRiskLevel::High,
                requires_confirmation: true,
                requires_non_tx: false,
                risk_reason: Some(
                    "删除索引可能影响查询性能或移除唯一约束，请核对后确认执行。".to_owned(),
                ),
            });
            step_index += 1;
        }

        // 6. Table rename executes last
        if let Some(alter_tbl) = &draft.alter_table
            && let Some(new_name) = alter_tbl
                .new_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != draft.target.object_name)
        {
            validate_sql_identifier(new_name, "table")?;
            post_apply_target.object_name = new_name.to_owned();
            steps.push(DdlPlanStep {
                step_index,
                target_kind: DdlStepTargetKind::AlterTable,
                target_name: new_name.to_owned(),
                summary: format!("重命名表 {} → {new_name}", draft.target.object_name),
                sql: format!("ALTER TABLE {tbl} RENAME TO {}", quote_pg_ident(new_name)),
                risk_level: SchemaRiskLevel::High,
                requires_confirmation: true,
                requires_non_tx: false,
                risk_reason: Some(
                    "重命名表可能影响视图、外键或应用查询引用，请核对后确认执行。".to_owned(),
                ),
            });
        }

        let has_non_tx_step = steps.iter().any(|s| s.requires_non_tx);
        let transaction_notice = if has_non_tx_step {
            "包含 CONCURRENTLY 索引构建：常规步骤在短事务内提交，CONCURRENTLY 步骤将在事务外独立执行，失败不会回滚且可能遗留 INVALID 索引。"
                .to_owned()
        } else {
            "PostgreSQL 常规 DDL 在独立短事务内执行，遇错自动回滚。".to_owned()
        };

        Ok(CompiledDdlSteps {
            steps,
            post_apply_target,
            transaction_notice,
            warnings,
        })
    }

    fn compile_create_table_steps(
        &self,
        draft: &CreateTableDraft,
        _server_version: Option<&ServerVersion>,
        features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError> {
        let mut seen_cols = HashSet::new();
        let mut pk_cols: Vec<String> = Vec::new();
        let mut col_defs: Vec<String> = Vec::with_capacity(draft.columns.len());
        let mut pg_comment_steps: Vec<(String, String)> = Vec::new();
        let mut warnings: Vec<String> = Vec::new();

        let schema = draft.target.schema.as_deref().unwrap_or("public");
        let tbl = qualified_table(schema, &draft.target.object_name);

        for col in &draft.columns {
            validate_sql_identifier(&col.name, "column")?;
            if !seen_cols.insert(col.name.to_ascii_lowercase()) {
                return Err(EngineError::new(
                    ErrorCategory::Syntax,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("新建表存在重复列名 `{}`。", col.name),
                    "请确保所有列名唯一。",
                ));
            }
            let data_type = col.data_type.trim();
            if data_type.is_empty() {
                return Err(EngineError::new(
                    ErrorCategory::Syntax,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("列 `{}` 缺少数据类型。", col.name),
                    "请为每一列填写有效的方言数据类型。",
                ));
            }
            if col.auto_increment_or_identity {
                let lower_type = data_type.to_ascii_lowercase();
                let base_type = lower_type
                    .split(['(', ' '])
                    .next()
                    .unwrap_or(&lower_type)
                    .trim();
                if matches!(base_type, "serial" | "smallserial" | "bigserial") {
                    return Err(EngineError::new(
                        ErrorCategory::Syntax,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        format!(
                            "PostgreSQL 列 `{}` 使用 `{data_type}` 已自带序列，不能再叠加 GENERATED BY DEFAULT AS IDENTITY。",
                            col.name
                        ),
                        "请改用 bigint/integer + 自增，或取消勾选自增选项。",
                    ));
                }
                if features.is_some_and(|f| !f.supports_identity_columns) {
                    warnings.push(format!(
                        "当前 PostgreSQL 版本不支持 GENERATED AS IDENTITY（列 `{}` 需 PG 10+）。",
                        col.name
                    ));
                }
            }
            if col.is_primary_key {
                pk_cols.push(col.name.clone());
            }

            let nullable_clause =
                if col.nullable && !col.is_primary_key && !col.auto_increment_or_identity {
                    " NULL"
                } else {
                    " NOT NULL"
                };
            let identity_or_def = if col.auto_increment_or_identity {
                " GENERATED BY DEFAULT AS IDENTITY".to_owned()
            } else {
                format_column_default_clause(EngineKind::Postgres, data_type, &col.default_value)
            };
            col_defs.push(format!(
                "  {} {data_type}{nullable_clause}{identity_or_def}",
                quote_pg_ident(&col.name)
            ));
            if let Some(c) = col
                .comment
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                pg_comment_steps.push((
                    col.name.clone(),
                    format!(
                        "COMMENT ON COLUMN {tbl}.{} IS {}",
                        quote_pg_ident(&col.name),
                        quote_sql_string(c)
                    ),
                ));
            }
        }

        if !pk_cols.is_empty() {
            let quoted_pks: Vec<String> = pk_cols.iter().map(|c| quote_pg_ident(c)).collect();
            col_defs.push(format!("  PRIMARY KEY ({})", quoted_pks.join(", ")));
        }

        let create_sql = format!("CREATE TABLE {tbl} (\n{}\n)", col_defs.join(",\n"));
        let mut steps = vec![DdlPlanStep {
            step_index: 0,
            target_kind: DdlStepTargetKind::CreateTable,
            target_name: draft.target.object_name.clone(),
            summary: format!(
                "新建表 {}（{} 列）",
                draft.target.object_name,
                draft.columns.len()
            ),
            sql: create_sql,
            risk_level: SchemaRiskLevel::Low,
            requires_confirmation: false,
            requires_non_tx: false,
            risk_reason: None,
        }];

        let mut idx = 1u32;
        if let Some(c) = draft
            .comment
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            steps.push(DdlPlanStep {
                step_index: idx,
                target_kind: DdlStepTargetKind::CreateTable,
                target_name: draft.target.object_name.clone(),
                summary: format!("设置表 {} 注释", draft.target.object_name),
                sql: format!("COMMENT ON TABLE {tbl} IS {}", quote_sql_string(c)),
                risk_level: SchemaRiskLevel::Low,
                requires_confirmation: false,
                requires_non_tx: false,
                risk_reason: None,
            });
            idx += 1;
        }
        for (col_name, sql) in pg_comment_steps {
            steps.push(DdlPlanStep {
                step_index: idx,
                target_kind: DdlStepTargetKind::CreateTable,
                target_name: col_name.clone(),
                summary: format!("设置列 {col_name} 注释"),
                sql,
                risk_level: SchemaRiskLevel::Low,
                requires_confirmation: false,
                requires_non_tx: false,
                risk_reason: None,
            });
            idx += 1;
        }

        Ok(CompiledDdlSteps {
            steps,
            post_apply_target: draft.target.clone(),
            transaction_notice:
                "PostgreSQL 建表与注释将在单个短事务内原子执行，任一步失败将整体回滚。".to_owned(),
            warnings,
        })
    }
}

fn qualified_table(schema: &str, table: &str) -> String {
    format!("{}.{}", quote_pg_ident(schema), quote_pg_ident(table))
}

fn classify_alter_column_risk(col: &DraftAlterColumn) -> (SchemaRiskLevel, bool, Option<String>) {
    if col.is_generated_column {
        return (
            SchemaRiskLevel::High,
            true,
            Some(
                "生成列（GENERATED）的在线修改可能被服务端拒绝或丢失表达式，请核对后确认执行。"
                    .to_owned(),
            ),
        );
    }
    if col.original_name != col.new_name || col.data_type_changed {
        return (
            SchemaRiskLevel::High,
            true,
            Some(
                "修改列类型或重命名已有列可能导致数据截断、锁表或影响应用引用，请核对后确认执行。"
                    .to_owned(),
            ),
        );
    }
    if col.nullable_changed || col.charset_or_collation_changed {
        return (
            SchemaRiskLevel::Medium,
            true,
            Some(
                "修改列可空性或字符集/排序规则可能校验存量数据或触发锁表，请核对后确认执行。"
                    .to_owned(),
            ),
        );
    }
    (SchemaRiskLevel::Low, false, None)
}

fn summarize_alter_column(col: &DraftAlterColumn, data_type: &str) -> String {
    if col.original_name != col.new_name {
        return format!(
            "改名并修改列 {} → {} ({})",
            col.original_name, col.new_name, data_type
        );
    }
    if !col.data_type_changed
        && !col.nullable_changed
        && !col.charset_or_collation_changed
        && col.default_changed
        && !col.comment_changed
    {
        return format!("修改列 {} 默认值", col.original_name);
    }
    if !col.data_type_changed
        && !col.nullable_changed
        && !col.charset_or_collation_changed
        && !col.default_changed
        && col.comment_changed
    {
        return format!("修改列 {} 注释", col.original_name);
    }
    format!("修改列 {} ({})", col.original_name, data_type)
}

fn emit_add_column_sql(tbl: &str, col: &DraftAddColumn) -> Vec<String> {
    let data_type = col.data_type.trim();
    let mut sql = format!(
        "ALTER TABLE {tbl} ADD COLUMN {} {data_type}",
        quote_pg_ident(&col.name)
    );
    if let Some(co) = col.collation.as_deref().filter(|s| !s.trim().is_empty()) {
        sql.push_str(&format!(" COLLATE {}", quote_pg_ident(co.trim())));
    }
    if col.auto_increment_or_identity {
        sql.push_str(" GENERATED BY DEFAULT AS IDENTITY");
    }
    if !col.nullable {
        sql.push_str(" NOT NULL");
    }
    if !col.auto_increment_or_identity {
        sql.push_str(&format_column_default_clause(
            EngineKind::Postgres,
            data_type,
            &col.default_value,
        ));
    }
    let mut out = vec![sql];
    if let Some(comment) = col.comment.as_deref().filter(|c| !c.is_empty()) {
        out.push(format!(
            "COMMENT ON COLUMN {tbl}.{} IS {}",
            quote_pg_ident(&col.name),
            quote_sql_string(comment)
        ));
    }
    out
}

fn emit_alter_column_sql(tbl: &str, col: &DraftAlterColumn) -> Vec<String> {
    let data_type = col.data_type.trim();
    let mut out = Vec::new();
    let active_name = &col.new_name;
    if col.original_name != col.new_name {
        out.push(format!(
            "ALTER TABLE {tbl} RENAME COLUMN {} TO {}",
            quote_pg_ident(&col.original_name),
            quote_pg_ident(&col.new_name)
        ));
    }
    if col.data_type_changed || col.charset_or_collation_changed {
        let mut type_sql = format!(
            "ALTER TABLE {tbl} ALTER COLUMN {} TYPE {data_type}",
            quote_pg_ident(active_name)
        );
        if let Some(co) = col.collation.as_deref().filter(|s| !s.trim().is_empty()) {
            type_sql.push_str(&format!(" COLLATE {}", quote_pg_ident(co.trim())));
        }
        out.push(type_sql);
    }
    if col.nullable_changed {
        out.push(format!(
            "ALTER TABLE {tbl} ALTER COLUMN {} {}",
            quote_pg_ident(active_name),
            if col.nullable {
                "DROP NOT NULL"
            } else {
                "SET NOT NULL"
            }
        ));
    }
    if col.default_changed {
        match &col.default_value {
            ColumnDefaultKind::None => {
                out.push(format!(
                    "ALTER TABLE {tbl} ALTER COLUMN {} DROP DEFAULT",
                    quote_pg_ident(active_name)
                ));
            }
            def => {
                let clause = format_column_default_clause(EngineKind::Postgres, data_type, def);
                let expr = clause.trim_start_matches(" DEFAULT ");
                out.push(format!(
                    "ALTER TABLE {tbl} ALTER COLUMN {} SET DEFAULT {expr}",
                    quote_pg_ident(active_name)
                ));
            }
        }
    }
    if col.comment_changed {
        match col.comment.as_deref().filter(|c| !c.is_empty()) {
            Some(comment) => out.push(format!(
                "COMMENT ON COLUMN {tbl}.{} IS {}",
                quote_pg_ident(active_name),
                quote_sql_string(comment)
            )),
            None => out.push(format!(
                "COMMENT ON COLUMN {tbl}.{} IS NULL",
                quote_pg_ident(active_name)
            )),
        }
    }
    out
}

fn emit_add_index_sql(tbl: &str, schema: &str, idx: &DraftAddIndex) -> Vec<String> {
    let unique_kw = if idx.kind == IndexKind::Unique {
        "UNIQUE "
    } else {
        ""
    };
    let concurrently_kw = if idx.concurrently {
        "CONCURRENTLY "
    } else {
        ""
    };
    let method = idx.method.trim().to_ascii_lowercase();
    let using_clause = if method.is_empty() {
        String::new()
    } else {
        format!(" USING {method}")
    };
    let parts: Vec<String> = idx
        .key_parts
        .iter()
        .map(|kp| {
            let mut s = quote_pg_ident(&kp.column_name);
            if kp.direction == IndexSortDirection::Desc {
                s.push_str(" DESC");
            }
            s
        })
        .collect();
    let sql = format!(
        "CREATE {unique_kw}INDEX {concurrently_kw}{} ON {tbl}{using_clause} ({})",
        quote_pg_ident(&idx.name),
        parts.join(", ")
    );
    let mut out = vec![sql];
    if let Some(comment) = idx.comment.as_deref().filter(|c| !c.is_empty()) {
        out.push(format!(
            "COMMENT ON INDEX {}.{} IS {}",
            quote_pg_ident(schema),
            quote_pg_ident(&idx.name),
            quote_sql_string(comment)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::{
        ColumnDefaultKind, ConnectionId, CreateTableDraft, DialectDdlPlanner, DraftAddIndex,
        DraftAlterColumn, DraftAlterTable, DraftCreateColumn, DraftIndexKeyPart, EngineKind,
        IndexKind, IndexSortDirection, ObjectIdentity, ObjectType, SchemaRiskLevel,
        TableSchemaDraft,
    };

    fn pg_identity(table: &str) -> ObjectIdentity {
        ObjectIdentity {
            connection_id: ConnectionId("c-pg".to_owned()),
            config_revision: 1,
            account_context: "dev@localhost".to_owned(),
            database: "tableray".to_owned(),
            schema: Some("public".to_owned()),
            object_type: ObjectType::Table,
            object_name: table.to_owned(),
        }
    }

    #[test]
    fn pg_alter_rename_and_type_requires_confirmation_and_emits_two_statements() {
        let planner = PostgresDdlPlanner;
        let draft = TableSchemaDraft {
            target: pg_identity("orders"),
            engine_kind: EngineKind::Postgres,
            base_snapshot_revision: 1,
            base_schema_digest: "d".to_owned(),
            alter_table: None,
            add_columns: Vec::new(),
            alter_columns: vec![DraftAlterColumn {
                original_name: "note".to_owned(),
                new_name: "remark".to_owned(),
                data_type: "text".to_owned(),
                nullable: true,
                default_value: ColumnDefaultKind::None,
                charset: None,
                collation: None,
                comment: None,
                data_type_changed: true,
                nullable_changed: false,
                default_changed: false,
                comment_changed: false,
                charset_or_collation_changed: false,
                preserve_auto_increment: false,
                preserve_on_update: None,
                is_generated_column: false,
            }],
            drop_columns: Vec::new(),
            add_indexes: Vec::new(),
            drop_indexes: Vec::new(),
        };
        let compiled = planner
            .compile_alter_table_steps(None, &draft, None, None)
            .expect("compile");
        assert_eq!(compiled.steps.len(), 2);
        assert!(compiled.steps[0].sql.contains("RENAME COLUMN"));
        assert!(
            compiled.steps[1]
                .sql
                .contains("ALTER COLUMN \"remark\" TYPE text")
        );
        assert!(compiled.steps.iter().all(|s| s.requires_confirmation));
        assert!(
            compiled
                .steps
                .iter()
                .all(|s| s.risk_level == SchemaRiskLevel::High)
        );
    }

    #[test]
    fn pg_comment_only_is_low_risk_and_concurrent_index_is_non_tx() {
        let planner = PostgresDdlPlanner;
        let draft = TableSchemaDraft {
            target: pg_identity("orders"),
            engine_kind: EngineKind::Postgres,
            base_snapshot_revision: 1,
            base_schema_digest: "d".to_owned(),
            alter_table: None,
            add_columns: Vec::new(),
            alter_columns: vec![DraftAlterColumn {
                original_name: "note".to_owned(),
                new_name: "note".to_owned(),
                data_type: "text".to_owned(),
                nullable: true,
                default_value: ColumnDefaultKind::None,
                charset: None,
                collation: None,
                comment: Some("订单备注".to_owned()),
                data_type_changed: false,
                nullable_changed: false,
                default_changed: false,
                comment_changed: true,
                charset_or_collation_changed: false,
                preserve_auto_increment: false,
                preserve_on_update: None,
                is_generated_column: false,
            }],
            drop_columns: Vec::new(),
            add_indexes: vec![DraftAddIndex {
                name: "idx_orders_note".to_owned(),
                kind: IndexKind::Regular,
                method: "btree".to_owned(),
                key_parts: vec![DraftIndexKeyPart {
                    column_name: "note".to_owned(),
                    direction: IndexSortDirection::Asc,
                    prefix_length: None,
                }],
                comment: None,
                concurrently: true,
            }],
            drop_indexes: Vec::new(),
        };
        let compiled = planner
            .compile_alter_table_steps(None, &draft, None, None)
            .expect("compile");
        assert_eq!(compiled.steps.len(), 2);
        assert_eq!(compiled.steps[0].risk_level, SchemaRiskLevel::Low);
        assert!(!compiled.steps[0].requires_confirmation);
        assert!(compiled.steps[1].sql.contains("CREATE INDEX CONCURRENTLY"));
        assert!(compiled.steps[1].requires_non_tx);
    }

    #[test]
    fn pg_create_table_emits_identity_and_comments_and_table_properties() {
        let planner = PostgresDdlPlanner;
        let create = CreateTableDraft {
            target: pg_identity("audit_logs"),
            engine_kind: EngineKind::Postgres,
            comment: Some("审计日志".to_owned()),
            engine: None,
            charset: None,
            collation: None,
            columns: vec![
                DraftCreateColumn {
                    name: "id".to_owned(),
                    data_type: "bigint".to_owned(),
                    nullable: false,
                    is_primary_key: true,
                    auto_increment_or_identity: true,
                    default_value: ColumnDefaultKind::None,
                    comment: Some("主键".to_owned()),
                },
                DraftCreateColumn {
                    name: "payload".to_owned(),
                    data_type: "jsonb".to_owned(),
                    nullable: false,
                    is_primary_key: false,
                    auto_increment_or_identity: false,
                    default_value: ColumnDefaultKind::Expression("'{}'::jsonb".to_owned()),
                    comment: None,
                },
            ],
        };
        let compiled = planner
            .compile_create_table_steps(&create, None, None)
            .expect("create");
        assert!(
            compiled.steps[0]
                .sql
                .contains("GENERATED BY DEFAULT AS IDENTITY")
        );
        assert!(
            compiled
                .steps
                .iter()
                .any(|s| s.sql.contains("COMMENT ON TABLE"))
        );
        assert!(
            compiled
                .steps
                .iter()
                .any(|s| s.sql.contains("COMMENT ON COLUMN"))
        );

        let prop_draft = TableSchemaDraft {
            target: pg_identity("audit_logs"),
            engine_kind: EngineKind::Postgres,
            base_snapshot_revision: 1,
            base_schema_digest: "d".to_owned(),
            alter_table: Some(DraftAlterTable {
                new_name: Some("audit_logs_v2".to_owned()),
                comment_changed: true,
                comment: Some("新备注".to_owned()),
                charset: None,
                collation: None,
                convert_existing_columns: false,
                engine: None,
                row_format: None,
                auto_increment: None,
            }),
            add_columns: Vec::new(),
            alter_columns: Vec::new(),
            drop_columns: Vec::new(),
            add_indexes: Vec::new(),
            drop_indexes: Vec::new(),
        };
        let prop_compiled = planner
            .compile_alter_table_steps(None, &prop_draft, None, None)
            .expect("props");
        assert_eq!(prop_compiled.steps.len(), 2);
        assert!(prop_compiled.steps[0].sql.contains("COMMENT ON TABLE"));
        assert!(prop_compiled.steps[1].sql.contains("RENAME TO"));
    }
}
