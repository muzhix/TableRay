use tableray_domain::{
    ColumnDefaultKind, ColumnPosition, DdlExecutionEligibility, DdlPlanStep, DdlStepTargetKind,
    Dialect, DraftAddColumn, DraftAddIndex, DraftAlterColumn, DraftAlterTable, EngineError,
    ErrorCategory, ExecutionPhase, IndexKind, IndexSortDirection, KnownEffect, SafetyProfile,
    SchemaRiskLevel, SingleTableDdlPlan, TableSchemaDraft, validate_sql_identifier,
};

/// Deterministically compiles a local `TableSchemaDraft` into an immutable `SingleTableDdlPlan`
/// with dialect-accurate SQL, risk classification, and 1.0 whitelist eligibility (`blueprint.md §7.2`).
pub fn build_single_table_ddl_plan(
    draft: &TableSchemaDraft,
    safety_profile: SafetyProfile,
) -> Result<SingleTableDdlPlan, EngineError> {
    validate_sql_identifier(&draft.target.database, "database")?;
    if let Some(schema) = &draft.target.schema {
        validate_sql_identifier(schema, "schema")?;
    }
    validate_sql_identifier(&draft.target.object_name, "table")?;

    let mut steps: Vec<DdlPlanStep> = Vec::new();
    let mut uncovered_warnings: Vec<String> = Vec::new();
    let mut step_index: u32 = 0;

    // 0. Non-rename table-level metadata changes (comment / charset / engine / row_format / auto_increment)
    if let Some(alter_tbl) = &draft.alter_table {
        append_table_property_steps(
            draft,
            alter_tbl,
            &mut steps,
            &mut uncovered_warnings,
            &mut step_index,
        )?;
    }

    // 1. Add columns (1.0 whitelist executable)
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

        let risk = if !col.nullable
            && matches!(col.default_value, ColumnDefaultKind::None)
            && !col.auto_increment_or_identity
        {
            SchemaRiskLevel::Medium
        } else {
            SchemaRiskLevel::Low
        };

        let sql_list = emit_add_column_sql(draft, col)?;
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
                is_whitelist_executable: true,
                block_reason: None,
            });
            step_index += 1;
        }
    }

    // 2. Alter existing columns (1.0 PlanOnlyHighRisk)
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
            uncovered_warnings.push(format!(
                "列 `{}` 为生成列（GENERATED），在线修改可能被数据库拒绝或丢失生成表达式，请先在 SQL 标签人工核对。",
                col.original_name
            ));
        }

        let sql_list = emit_alter_column_sql(draft, col)?;
        for sql in sql_list {
            let summary = if col.original_name != col.new_name {
                format!(
                    "改名并修改列 {} → {} ({})",
                    col.original_name, col.new_name, data_type
                )
            } else {
                format!("修改列 {} ({})", col.original_name, data_type)
            };
            steps.push(DdlPlanStep {
                step_index,
                target_kind: DdlStepTargetKind::AlterColumn,
                target_name: col.original_name.clone(),
                summary,
                sql,
                risk_level: SchemaRiskLevel::High,
                is_whitelist_executable: false,
                block_reason: Some(
                    "1.0 修改或重命名已有列属于高风险变更，请核对后通过 SQL 标签执行。".to_owned(),
                ),
            });
            step_index += 1;
        }
    }

    // 3. Drop columns (1.0 PlanOnlyHighRisk)
    for col_name in &draft.drop_columns {
        validate_sql_identifier(col_name, "column")?;
        let sql = emit_drop_column_sql(draft, col_name);
        steps.push(DdlPlanStep {
            step_index,
            target_kind: DdlStepTargetKind::DropColumn,
            target_name: col_name.clone(),
            summary: format!("删除列 {col_name}"),
            sql,
            risk_level: SchemaRiskLevel::High,
            is_whitelist_executable: false,
            block_reason: Some(
                "1.0 删除列属于不可逆高风险变更，请核对后通过 SQL 标签执行。".to_owned(),
            ),
        });
        step_index += 1;
    }

    // 4. Add indexes (Regular/Unique B-Tree without CONCURRENTLY -> 1.0 whitelist; others -> PlanOnly)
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
        let is_standard_kind = matches!(idx.kind, IndexKind::Regular | IndexKind::Unique);
        let whitelist_ok = is_standard_kind && is_standard_method && !idx.concurrently;

        let risk = if idx.kind == IndexKind::Unique || !whitelist_ok {
            SchemaRiskLevel::Medium
        } else {
            SchemaRiskLevel::Low
        };
        let block_reason = if whitelist_ok {
            None
        } else if idx.concurrently {
            Some("CONCURRENTLY 索引构建不能在事务内执行，请发送到 SQL 标签执行。".to_owned())
        } else {
            Some(
                "非常规索引类型或算法（如 FULLTEXT / SPATIAL / GIN / GiST）需通过 SQL 标签执行。"
                    .to_owned(),
            )
        };

        if !whitelist_ok {
            uncovered_warnings.push(format!(
                "索引 {} 属于高级/并发索引，已降级为 PlanOnly 预览。",
                idx.name
            ));
        }

        let sql_list = emit_add_index_sql(draft, idx)?;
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
                is_whitelist_executable: whitelist_ok,
                block_reason: block_reason.clone(),
            });
            step_index += 1;
        }
    }

    // 5. Drop indexes (1.0 PlanOnlyHighRisk)
    for idx_name in &draft.drop_indexes {
        validate_sql_identifier(idx_name, "index")?;
        let sql = emit_drop_index_sql(draft, idx_name);
        steps.push(DdlPlanStep {
            step_index,
            target_kind: DdlStepTargetKind::DropIndex,
            target_name: idx_name.clone(),
            summary: format!("删除索引 {idx_name}"),
            sql,
            risk_level: SchemaRiskLevel::High,
            is_whitelist_executable: false,
            block_reason: Some(
                "1.0 删除索引可能影响查询性能或唯一约束，请核对后通过 SQL 标签执行。".to_owned(),
            ),
        });
        step_index += 1;
    }

    // 6. Table rename MUST execute last so prior column/index statements still reference the old name.
    if let Some(alter_tbl) = &draft.alter_table
        && let Some(new_name) = alter_tbl
            .new_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != draft.target.object_name)
    {
        validate_sql_identifier(new_name, "table")?;
        let sql = emit_rename_table_sql(draft, new_name);
        steps.push(DdlPlanStep {
            step_index,
            target_kind: DdlStepTargetKind::AlterTable,
            target_name: new_name.to_owned(),
            summary: format!("重命名表 {} → {new_name}", draft.target.object_name),
            sql,
            risk_level: SchemaRiskLevel::High,
            is_whitelist_executable: false,
            block_reason: Some(
                "1.0 重命名表属于高风险变更（可能影响视图、外键或应用引用），请核对后通过 SQL 标签执行。"
                    .to_owned(),
            ),
        });
    }

    if steps.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "当前结构草稿没有可生成的变更。",
            "请先在结构或索引视图中添加变更后再预览或提交。",
        ));
    }

    let overall_risk = steps
        .iter()
        .map(|s| s.risk_level)
        .max()
        .unwrap_or(SchemaRiskLevel::Low);

    let eligibility = if safety_profile == SafetyProfile::ReadOnlyGuard {
        DdlExecutionEligibility::BlockedByPolicy
    } else if steps.iter().all(|s| s.is_whitelist_executable) {
        DdlExecutionEligibility::ExecutableWhitelist
    } else {
        DdlExecutionEligibility::PlanOnlyHighRisk
    };

    let transaction_notice = match draft.dialect {
        Dialect::MySql84 => {
            "MySQL DDL 会隐式提交且无法回滚，执行前请仔细核对目标环境与表名。".to_owned()
        }
        Dialect::Postgres17 => {
            "PostgreSQL 常规 DDL 在独立短事务内执行，遇错自动回滚（CONCURRENTLY 除外）。".to_owned()
        }
    };

    let combined_sql = steps
        .iter()
        .map(|s| {
            if s.sql.trim_end().ends_with(';') {
                s.sql.clone()
            } else {
                format!("{};", s.sql)
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    Ok(SingleTableDdlPlan {
        plan_id: format!("plan_{}", ulid::Ulid::new()),
        target: draft.target.clone(),
        dialect: draft.dialect,
        base_snapshot_revision: draft.base_snapshot_revision,
        base_schema_digest: draft.base_schema_digest.clone(),
        eligibility,
        overall_risk,
        transaction_notice,
        steps,
        combined_sql,
        uncovered_warnings,
    })
}

fn quote_mysql(ident: &str) -> String {
    format!("`{}`", ident.replace('`', "``"))
}

fn quote_pg(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

fn quote_sql_string(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn qualified_table(draft: &TableSchemaDraft) -> String {
    match draft.dialect {
        Dialect::MySql84 => format!(
            "{}.{}",
            quote_mysql(&draft.target.database),
            quote_mysql(&draft.target.object_name)
        ),
        Dialect::Postgres17 => {
            let schema = draft.target.schema.as_deref().unwrap_or("public");
            format!(
                "{}.{}",
                quote_pg(schema),
                quote_pg(&draft.target.object_name)
            )
        }
    }
}

fn format_default_clause(dialect: Dialect, def: &ColumnDefaultKind) -> String {
    match def {
        ColumnDefaultKind::None => String::new(),
        ColumnDefaultKind::Null => " DEFAULT NULL".to_owned(),
        ColumnDefaultKind::Literal(val) => {
            let trimmed = val.trim();
            if (trimmed.starts_with('\'') && trimmed.ends_with('\''))
                || trimmed.eq_ignore_ascii_case("true")
                || trimmed.eq_ignore_ascii_case("false")
                || trimmed.parse::<f64>().is_ok()
            {
                format!(" DEFAULT {trimmed}")
            } else {
                format!(" DEFAULT {}", quote_sql_string(val))
            }
        }
        ColumnDefaultKind::Expression(expr) => {
            let trimmed = expr.trim();
            match dialect {
                Dialect::MySql84 => {
                    let upper = trimmed.to_ascii_uppercase();
                    if upper == "CURRENT_TIMESTAMP"
                        || upper.starts_with("CURRENT_TIMESTAMP(")
                        || (trimmed.starts_with('(') && trimmed.ends_with(')'))
                    {
                        format!(" DEFAULT {trimmed}")
                    } else {
                        format!(" DEFAULT ({trimmed})")
                    }
                }
                Dialect::Postgres17 => format!(" DEFAULT {trimmed}"),
            }
        }
    }
}

fn emit_add_column_sql(
    draft: &TableSchemaDraft,
    col: &DraftAddColumn,
) -> Result<Vec<String>, EngineError> {
    let tbl = qualified_table(draft);
    let data_type = col.data_type.trim();
    match draft.dialect {
        Dialect::MySql84 => {
            let mut sql = format!(
                "ALTER TABLE {tbl} ADD COLUMN {} {data_type}",
                quote_mysql(&col.name)
            );
            if let Some(cs) = col.charset.as_deref().filter(|s| !s.trim().is_empty()) {
                sql.push_str(&format!(" CHARACTER SET {}", cs.trim()));
            }
            if let Some(co) = col.collation.as_deref().filter(|s| !s.trim().is_empty()) {
                sql.push_str(&format!(" COLLATE {}", co.trim()));
            }
            sql.push_str(if col.nullable { " NULL" } else { " NOT NULL" });
            if col.auto_increment_or_identity {
                sql.push_str(" AUTO_INCREMENT");
            } else {
                sql.push_str(&format_default_clause(Dialect::MySql84, &col.default_value));
            }
            if let Some(comment) = col.comment.as_deref().filter(|c| !c.is_empty()) {
                sql.push_str(&format!(" COMMENT {}", quote_sql_string(comment)));
            }
            match &col.position {
                ColumnPosition::End => {}
                ColumnPosition::First => sql.push_str(" FIRST"),
                ColumnPosition::After(after_col) => {
                    validate_sql_identifier(after_col, "column")?;
                    sql.push_str(&format!(" AFTER {}", quote_mysql(after_col)));
                }
            }
            Ok(vec![sql])
        }
        Dialect::Postgres17 => {
            let mut sql = format!(
                "ALTER TABLE {tbl} ADD COLUMN {} {data_type}",
                quote_pg(&col.name)
            );
            if let Some(co) = col.collation.as_deref().filter(|s| !s.trim().is_empty()) {
                sql.push_str(&format!(" COLLATE {}", quote_pg(co.trim())));
            }
            if col.auto_increment_or_identity {
                sql.push_str(" GENERATED BY DEFAULT AS IDENTITY");
            }
            if !col.nullable {
                sql.push_str(" NOT NULL");
            }
            if !col.auto_increment_or_identity {
                sql.push_str(&format_default_clause(
                    Dialect::Postgres17,
                    &col.default_value,
                ));
            }
            let mut out = vec![sql];
            if let Some(comment) = col.comment.as_deref().filter(|c| !c.is_empty()) {
                out.push(format!(
                    "COMMENT ON COLUMN {tbl}.{} IS {}",
                    quote_pg(&col.name),
                    quote_sql_string(comment)
                ));
            }
            Ok(out)
        }
    }
}

fn emit_alter_column_sql(
    draft: &TableSchemaDraft,
    col: &DraftAlterColumn,
) -> Result<Vec<String>, EngineError> {
    let tbl = qualified_table(draft);
    let data_type = col.data_type.trim();
    match draft.dialect {
        Dialect::MySql84 => {
            let mut sql = if col.original_name != col.new_name {
                format!(
                    "ALTER TABLE {tbl} CHANGE COLUMN {} {} {data_type}",
                    quote_mysql(&col.original_name),
                    quote_mysql(&col.new_name)
                )
            } else {
                format!(
                    "ALTER TABLE {tbl} MODIFY COLUMN {} {data_type}",
                    quote_mysql(&col.original_name)
                )
            };
            if let Some(cs) = col.charset.as_deref().filter(|s| !s.trim().is_empty()) {
                sql.push_str(&format!(" CHARACTER SET {}", cs.trim()));
            }
            if let Some(co) = col.collation.as_deref().filter(|s| !s.trim().is_empty()) {
                sql.push_str(&format!(" COLLATE {}", co.trim()));
            }
            sql.push_str(if col.nullable { " NULL" } else { " NOT NULL" });
            if col.preserve_auto_increment {
                sql.push_str(" AUTO_INCREMENT");
            } else {
                sql.push_str(&format_default_clause(Dialect::MySql84, &col.default_value));
            }
            if let Some(on_upd) = col
                .preserve_on_update
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                sql.push_str(&format!(" ON UPDATE {on_upd}"));
            }
            if let Some(comment) = col.comment.as_deref().filter(|c| !c.is_empty()) {
                sql.push_str(&format!(" COMMENT {}", quote_sql_string(comment)));
            }
            Ok(vec![sql])
        }
        Dialect::Postgres17 => {
            let mut out = Vec::new();
            let active_name = &col.new_name;
            if col.original_name != col.new_name {
                out.push(format!(
                    "ALTER TABLE {tbl} RENAME COLUMN {} TO {}",
                    quote_pg(&col.original_name),
                    quote_pg(&col.new_name)
                ));
            }
            if col.data_type_changed {
                let mut type_sql = format!(
                    "ALTER TABLE {tbl} ALTER COLUMN {} TYPE {data_type}",
                    quote_pg(active_name)
                );
                if let Some(co) = col.collation.as_deref().filter(|s| !s.trim().is_empty()) {
                    type_sql.push_str(&format!(" COLLATE {}", quote_pg(co.trim())));
                }
                out.push(type_sql);
            }
            if col.nullable_changed {
                out.push(format!(
                    "ALTER TABLE {tbl} ALTER COLUMN {} {}",
                    quote_pg(active_name),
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
                            quote_pg(active_name)
                        ));
                    }
                    def => {
                        let clause = format_default_clause(Dialect::Postgres17, def);
                        let expr = clause.trim_start_matches(" DEFAULT ");
                        out.push(format!(
                            "ALTER TABLE {tbl} ALTER COLUMN {} SET DEFAULT {expr}",
                            quote_pg(active_name)
                        ));
                    }
                }
            }
            if col.comment_changed {
                match col.comment.as_deref().filter(|c| !c.is_empty()) {
                    Some(comment) => out.push(format!(
                        "COMMENT ON COLUMN {tbl}.{} IS {}",
                        quote_pg(active_name),
                        quote_sql_string(comment)
                    )),
                    None => out.push(format!(
                        "COMMENT ON COLUMN {tbl}.{} IS NULL",
                        quote_pg(active_name)
                    )),
                }
            }
            Ok(out)
        }
    }
}

fn emit_drop_column_sql(draft: &TableSchemaDraft, col_name: &str) -> String {
    let tbl = qualified_table(draft);
    match draft.dialect {
        Dialect::MySql84 => format!("ALTER TABLE {tbl} DROP COLUMN {}", quote_mysql(col_name)),
        Dialect::Postgres17 => format!("ALTER TABLE {tbl} DROP COLUMN {}", quote_pg(col_name)),
    }
}

fn emit_add_index_sql(
    draft: &TableSchemaDraft,
    idx: &DraftAddIndex,
) -> Result<Vec<String>, EngineError> {
    let tbl = qualified_table(draft);
    match draft.dialect {
        Dialect::MySql84 => {
            let kind_kw = match idx.kind {
                IndexKind::Unique => "UNIQUE INDEX",
                IndexKind::Fulltext => "FULLTEXT INDEX",
                IndexKind::Spatial => "SPATIAL INDEX",
                IndexKind::Regular | IndexKind::Primary => "INDEX",
            };
            let parts: Vec<String> = idx
                .key_parts
                .iter()
                .map(|kp| {
                    let mut s = quote_mysql(&kp.column_name);
                    if let Some(len) = kp.prefix_length.filter(|&l| l > 0) {
                        s.push_str(&format!("({len})"));
                    }
                    if kp.direction == IndexSortDirection::Desc {
                        s.push_str(" DESC");
                    }
                    s
                })
                .collect();
            let mut sql = format!(
                "ALTER TABLE {tbl} ADD {kind_kw} {} ({})",
                quote_mysql(&idx.name),
                parts.join(", ")
            );
            let method = idx.method.trim().to_ascii_uppercase();
            if !method.is_empty() && !matches!(idx.kind, IndexKind::Fulltext | IndexKind::Spatial) {
                sql.push_str(&format!(" USING {method}"));
            }
            if let Some(comment) = idx.comment.as_deref().filter(|c| !c.is_empty()) {
                sql.push_str(&format!(" COMMENT {}", quote_sql_string(comment)));
            }
            Ok(vec![sql])
        }
        Dialect::Postgres17 => {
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
                    let mut s = quote_pg(&kp.column_name);
                    if kp.direction == IndexSortDirection::Desc {
                        s.push_str(" DESC");
                    }
                    s
                })
                .collect();
            let sql = format!(
                "CREATE {unique_kw}INDEX {concurrently_kw}{} ON {tbl}{using_clause} ({})",
                quote_pg(&idx.name),
                parts.join(", ")
            );
            let mut out = vec![sql];
            if let Some(comment) = idx.comment.as_deref().filter(|c| !c.is_empty()) {
                let schema = draft.target.schema.as_deref().unwrap_or("public");
                out.push(format!(
                    "COMMENT ON INDEX {}.{} IS {}",
                    quote_pg(schema),
                    quote_pg(&idx.name),
                    quote_sql_string(comment)
                ));
            }
            Ok(out)
        }
    }
}

fn emit_drop_index_sql(draft: &TableSchemaDraft, idx_name: &str) -> String {
    let tbl = qualified_table(draft);
    match draft.dialect {
        Dialect::MySql84 => format!("ALTER TABLE {tbl} DROP INDEX {}", quote_mysql(idx_name)),
        Dialect::Postgres17 => {
            let schema = draft.target.schema.as_deref().unwrap_or("public");
            format!("DROP INDEX {}.{}", quote_pg(schema), quote_pg(idx_name))
        }
    }
}

fn validate_mysql_token(value: &str, field: &str) -> Result<String, EngineError> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        return Err(EngineError::new(
            ErrorCategory::Syntax,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("无效的 {field} 参数值：`{value}`。"),
            "仅允许使用字母、数字与下划线组成的合法方言关键字。",
        ));
    }
    Ok(trimmed.to_owned())
}

fn append_table_property_steps(
    draft: &TableSchemaDraft,
    alter: &DraftAlterTable,
    steps: &mut Vec<DdlPlanStep>,
    uncovered_warnings: &mut Vec<String>,
    step_index: &mut u32,
) -> Result<(), EngineError> {
    let tbl = qualified_table(draft);
    let tbl_name = draft.target.object_name.clone();

    if alter.comment_changed {
        let (sql, summary) = match draft.dialect {
            Dialect::MySql84 => {
                let text = alter.comment.as_deref().unwrap_or("");
                (
                    format!("ALTER TABLE {tbl} COMMENT = {}", quote_sql_string(text)),
                    if text.is_empty() {
                        "清空表注释".to_owned()
                    } else {
                        "修改表注释".to_owned()
                    },
                )
            }
            Dialect::Postgres17 => match alter.comment.as_deref().filter(|c| !c.is_empty()) {
                Some(text) => (
                    format!("COMMENT ON TABLE {tbl} IS {}", quote_sql_string(text)),
                    "修改表注释".to_owned(),
                ),
                None => (
                    format!("COMMENT ON TABLE {tbl} IS NULL"),
                    "清空表注释".to_owned(),
                ),
            },
        };
        steps.push(DdlPlanStep {
            step_index: *step_index,
            target_kind: DdlStepTargetKind::AlterTable,
            target_name: tbl_name.clone(),
            summary,
            sql,
            risk_level: SchemaRiskLevel::Low,
            is_whitelist_executable: true,
            block_reason: None,
        });
        *step_index += 1;
    }

    if draft.dialect != Dialect::MySql84 {
        return Ok(());
    }

    let charset = alter
        .charset
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let collation = alter
        .collation
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if charset.is_some() || collation.is_some() {
        let cs = match charset {
            Some(v) => Some(validate_mysql_token(v, "charset")?),
            None => None,
        };
        let co = match collation {
            Some(v) => Some(validate_mysql_token(v, "collation")?),
            None => None,
        };
        if alter.convert_existing_columns {
            let cs_name = cs.clone().ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Syntax,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    "勾选「转换已有字符串列字符集」时必须指定目标字符集。".to_owned(),
                    "请先选择目标默认字符集。",
                )
            })?;
            let mut sql = format!("ALTER TABLE {tbl} CONVERT TO CHARACTER SET {cs_name}");
            if let Some(co_name) = &co {
                sql.push_str(&format!(" COLLATE {co_name}"));
            }
            uncovered_warnings.push(
                "CONVERT TO CHARACTER SET 会重建并转换已有字符串列数据，可能产生锁表与字符截断风险。"
                    .to_owned(),
            );
            steps.push(DdlPlanStep {
                step_index: *step_index,
                target_kind: DdlStepTargetKind::AlterTable,
                target_name: tbl_name.clone(),
                summary: format!("转换表与已有列字符集 ({cs_name})"),
                sql,
                risk_level: SchemaRiskLevel::High,
                is_whitelist_executable: false,
                block_reason: Some(
                    "CONVERT TO CHARACTER SET 属于全表重建高风险变更，请核对后通过 SQL 标签执行。"
                        .to_owned(),
                ),
            });
            *step_index += 1;
        } else {
            let mut clauses = Vec::new();
            if let Some(cs_name) = &cs {
                clauses.push(format!("DEFAULT CHARACTER SET {cs_name}"));
            }
            if let Some(co_name) = &co {
                clauses.push(format!("DEFAULT COLLATE {co_name}"));
            }
            let label = match (&cs, &co) {
                (Some(c), Some(l)) => format!("{c} / {l}"),
                (Some(c), None) => c.clone(),
                (None, Some(l)) => l.clone(),
                (None, None) => String::new(),
            };
            steps.push(DdlPlanStep {
                step_index: *step_index,
                target_kind: DdlStepTargetKind::AlterTable,
                target_name: tbl_name.clone(),
                summary: format!("修改表默认字符集与排序规则 ({label})"),
                sql: format!("ALTER TABLE {tbl} {}", clauses.join(" ")),
                risk_level: SchemaRiskLevel::Low,
                is_whitelist_executable: true,
                block_reason: None,
            });
            *step_index += 1;
        }
    }

    if let Some(raw_engine) = alter
        .engine
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let engine = validate_mysql_token(raw_engine, "engine")?;
        steps.push(DdlPlanStep {
            step_index: *step_index,
            target_kind: DdlStepTargetKind::AlterTable,
            target_name: tbl_name.clone(),
            summary: format!("修改表存储引擎 ({engine})"),
            sql: format!("ALTER TABLE {tbl} ENGINE = {engine}"),
            risk_level: SchemaRiskLevel::High,
            is_whitelist_executable: false,
            block_reason: Some(
                "修改存储引擎会重建全表并可能改变事务/外键语义，请核对后通过 SQL 标签执行。"
                    .to_owned(),
            ),
        });
        *step_index += 1;
    }

    if let Some(raw_rf) = alter
        .row_format
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let rf = validate_mysql_token(raw_rf, "row_format")?.to_ascii_uppercase();
        steps.push(DdlPlanStep {
            step_index: *step_index,
            target_kind: DdlStepTargetKind::AlterTable,
            target_name: tbl_name.clone(),
            summary: format!("修改表行格式 ({rf})"),
            sql: format!("ALTER TABLE {tbl} ROW_FORMAT = {rf}"),
            risk_level: SchemaRiskLevel::High,
            is_whitelist_executable: false,
            block_reason: Some(
                "修改行格式可能触发全表重建，请核对后通过 SQL 标签执行。".to_owned(),
            ),
        });
        *step_index += 1;
    }

    if let Some(next_auto_inc) = alter.auto_increment {
        steps.push(DdlPlanStep {
            step_index: *step_index,
            target_kind: DdlStepTargetKind::AlterTable,
            target_name: tbl_name,
            summary: format!("设置表 AUTO_INCREMENT = {next_auto_inc}"),
            sql: format!("ALTER TABLE {tbl} AUTO_INCREMENT = {next_auto_inc}"),
            risk_level: SchemaRiskLevel::Low,
            is_whitelist_executable: true,
            block_reason: None,
        });
        *step_index += 1;
    }

    Ok(())
}

fn emit_rename_table_sql(draft: &TableSchemaDraft, new_name: &str) -> String {
    match draft.dialect {
        Dialect::MySql84 => format!(
            "RENAME TABLE {}.{} TO {}.{}",
            quote_mysql(&draft.target.database),
            quote_mysql(&draft.target.object_name),
            quote_mysql(&draft.target.database),
            quote_mysql(new_name)
        ),
        Dialect::Postgres17 => {
            let tbl = qualified_table(draft);
            format!("ALTER TABLE {tbl} RENAME TO {}", quote_pg(new_name))
        }
    }
}
