use tableray_domain::{
    CREATE_TABLE_BASE_DIGEST, ColumnDefaultKind, ColumnPosition, CreateTableDraft,
    DdlExecutionEligibility, DdlPlanStep, DdlStepTargetKind, Dialect, DraftAddColumn,
    DraftAddIndex, DraftAlterColumn, DraftAlterTable, EngineError, ErrorCategory, ExecutionPhase,
    IndexKind, IndexSortDirection, KnownEffect, SafetyProfile, SchemaRiskLevel, SingleTableDdlPlan,
    TableSchemaDraft, validate_sql_identifier,
};

/// Deterministically compiles a local `TableSchemaDraft` into an immutable `SingleTableDdlPlan`
/// with dialect-accurate SQL, tiered risk classification, and in-place confirmation requirements
/// (`blueprint.md §7.2`).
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
    let mut post_apply_target = draft.target.clone();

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
                requires_confirmation,
                requires_non_tx: false,
                risk_reason: risk_reason.clone(),
            });
            step_index += 1;
        }
    }

    // 2. Alter existing columns (tiered risk: comment/default -> Low, nullability/charset -> Medium, type/rename -> High)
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
                "列 `{}` 为生成列（GENERATED），在线修改可能被数据库拒绝或丢失生成表达式，请仔细核对后再确认执行。",
                col.original_name
            ));
        }

        let (risk, requires_confirmation, risk_reason) = classify_alter_column_risk(col);
        let sql_list = emit_alter_column_sql(draft, col)?;
        for sql in sql_list {
            let summary = summarize_alter_column(col, data_type);
            steps.push(DdlPlanStep {
                step_index,
                target_kind: DdlStepTargetKind::AlterColumn,
                target_name: col.original_name.clone(),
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

    // 3. Drop columns (High risk, requires explicit confirmation)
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
            requires_confirmation: true,
            requires_non_tx: false,
            risk_reason: Some(
                "删除列属于不可逆高风险变更，列内数据将被永久移除，请核对后确认执行。".to_owned(),
            ),
        });
        step_index += 1;
    }

    // 4. Add indexes (Regular B-Tree -> Low; Unique / advanced / CONCURRENTLY -> Medium confirm required)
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
        let requires_non_tx = draft.dialect == Dialect::Postgres17 && idx.concurrently;

        let (risk, requires_confirmation, risk_reason) = if is_low_risk {
            (SchemaRiskLevel::Low, false, None)
        } else if requires_non_tx {
            uncovered_warnings.push(format!(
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
                requires_confirmation,
                requires_non_tx: sub_idx == 0 && requires_non_tx,
                risk_reason: risk_reason.clone(),
            });
            step_index += 1;
        }
    }

    // 5. Drop indexes (High risk, requires explicit confirmation)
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
            requires_confirmation: true,
            requires_non_tx: false,
            risk_reason: Some(
                "删除索引可能影响查询性能或移除唯一约束，请核对后确认执行。".to_owned(),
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
        post_apply_target.object_name = new_name.to_owned();
        let sql = emit_rename_table_sql(draft, new_name);
        steps.push(DdlPlanStep {
            step_index,
            target_kind: DdlStepTargetKind::AlterTable,
            target_name: new_name.to_owned(),
            summary: format!("重命名表 {} → {new_name}", draft.target.object_name),
            sql,
            risk_level: SchemaRiskLevel::High,
            requires_confirmation: true,
            requires_non_tx: false,
            risk_reason: Some(
                "重命名表可能影响视图、外键或应用查询引用，请核对后确认执行。".to_owned(),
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
    } else if steps.iter().any(|s| s.requires_confirmation) {
        DdlExecutionEligibility::ConfirmRequired
    } else {
        DdlExecutionEligibility::DirectLowRisk
    };

    let has_non_tx_step = steps.iter().any(|s| s.requires_non_tx);
    let transaction_notice = match draft.dialect {
        Dialect::MySql84 => {
            "MySQL DDL 会隐式提交且无法回滚，执行前请仔细核对目标环境与表名。".to_owned()
        }
        Dialect::Postgres17 if has_non_tx_step => {
            "包含 CONCURRENTLY 索引构建：常规步骤在短事务内提交，CONCURRENTLY 步骤将在事务外独立执行，失败不会回滚且可能遗留 INVALID 索引。"
                .to_owned()
        }
        Dialect::Postgres17 => {
            "PostgreSQL 常规 DDL 在独立短事务内执行，遇错自动回滚。".to_owned()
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
        post_apply_target,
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

/// Returns `true` only for numeric or boolean column types whose SQL literal defaults
/// should remain unquoted (e.g. `int`, `decimal(20,6)`, `boolean`, `bigint unsigned`).
fn is_numeric_or_bool_type(data_type: &str) -> bool {
    let trimmed = data_type.trim();
    let base = trimmed
        .split(|c: char| c == '(' || c.is_whitespace())
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        base.as_str(),
        "tinyint"
            | "smallint"
            | "mediumint"
            | "int"
            | "integer"
            | "bigint"
            | "int2"
            | "int4"
            | "int8"
            | "decimal"
            | "dec"
            | "numeric"
            | "fixed"
            | "float"
            | "float4"
            | "float8"
            | "double"
            | "real"
            | "serial"
            | "smallserial"
            | "bigserial"
            | "bit"
            | "year"
            | "money"
            | "bool"
            | "boolean"
    )
}

fn is_safely_single_quoted(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 2 || bytes[0] != b'\'' || bytes[bytes.len() - 1] != b'\'' {
        return false;
    }
    let inner = &bytes[1..bytes.len() - 1];
    let mut i = 0;
    while i < inner.len() {
        if inner[i] == b'\'' {
            if i + 1 < inner.len() && inner[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            return false;
        }
        i += 1;
    }
    true
}

fn format_default_clause(dialect: Dialect, data_type: &str, def: &ColumnDefaultKind) -> String {
    match def {
        ColumnDefaultKind::None => String::new(),
        ColumnDefaultKind::Null => " DEFAULT NULL".to_owned(),
        ColumnDefaultKind::Literal(val) => {
            let trimmed = val.trim();
            let already_quoted = is_safely_single_quoted(trimmed);
            let unquoted_numeric_or_bool = is_numeric_or_bool_type(data_type)
                && (trimmed.eq_ignore_ascii_case("true")
                    || trimmed.eq_ignore_ascii_case("false")
                    || trimmed.parse::<f64>().is_ok());
            if already_quoted || unquoted_numeric_or_bool {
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
                sql.push_str(&format_default_clause(
                    Dialect::MySql84,
                    data_type,
                    &col.default_value,
                ));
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
                    data_type,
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
            let is_only_simple_default_change = col.original_name == col.new_name
                && !col.data_type_changed
                && !col.nullable_changed
                && !col.comment_changed
                && !col.charset_or_collation_changed
                && col.default_changed
                && !col.preserve_auto_increment
                && !col.is_generated_column
                && matches!(
                    col.default_value,
                    ColumnDefaultKind::None
                        | ColumnDefaultKind::Null
                        | ColumnDefaultKind::Literal(_)
                );
            if is_only_simple_default_change {
                let col_q = quote_mysql(&col.original_name);
                let sql = match &col.default_value {
                    ColumnDefaultKind::None => {
                        format!("ALTER TABLE {tbl} ALTER COLUMN {col_q} DROP DEFAULT")
                    }
                    def => {
                        let clause = format_default_clause(Dialect::MySql84, data_type, def);
                        let expr = clause.trim_start_matches(" DEFAULT ");
                        format!("ALTER TABLE {tbl} ALTER COLUMN {col_q} SET DEFAULT {expr}")
                    }
                };
                return Ok(vec![sql]);
            }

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
                sql.push_str(&format_default_clause(
                    Dialect::MySql84,
                    data_type,
                    &col.default_value,
                ));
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
            if col.data_type_changed || col.charset_or_collation_changed {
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
                        let clause = format_default_clause(Dialect::Postgres17, data_type, def);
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
            requires_confirmation: false,
            requires_non_tx: false,
            risk_reason: None,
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
                requires_confirmation: true,
                requires_non_tx: false,
                risk_reason: Some(
                    "CONVERT TO CHARACTER SET 会重建全表并转换已有字符串列数据，请核对后确认执行。"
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
                requires_confirmation: false,
                requires_non_tx: false,
                risk_reason: None,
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
            requires_confirmation: true,
            requires_non_tx: false,
            risk_reason: Some(
                "修改存储引擎会重建全表并可能改变事务/外键语义，请核对后确认执行。".to_owned(),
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
            requires_confirmation: true,
            requires_non_tx: false,
            risk_reason: Some("修改行格式可能触发全表重建，请核对后确认执行。".to_owned()),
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
            requires_confirmation: false,
            requires_non_tx: false,
            risk_reason: None,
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

/// Deterministically compiles a `CreateTableDraft` into an immutable `SingleTableDdlPlan`
/// (`blueprint.md §7.2`, `M4-03`: low-risk direct execution on `Standard`, DB-name confirmation on `Protected`).
pub fn build_create_table_ddl_plan(
    draft: &CreateTableDraft,
    safety_profile: SafetyProfile,
) -> Result<SingleTableDdlPlan, EngineError> {
    validate_sql_identifier(&draft.target.database, "database")?;
    if let Some(schema) = &draft.target.schema {
        validate_sql_identifier(schema, "schema")?;
    }
    validate_sql_identifier(&draft.target.object_name, "table")?;

    if draft.columns.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Syntax,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "新建表至少需要包含 1 列定义。",
            "请至少添加 1 列后再生成建表 DDL。",
        ));
    }

    let mut seen_cols = std::collections::HashSet::new();
    let mut pk_cols: Vec<String> = Vec::new();
    let mut col_defs: Vec<String> = Vec::with_capacity(draft.columns.len());
    let mut pg_comment_steps: Vec<(String, String)> = Vec::new();

    let tbl = match draft.dialect {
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
    };

    let mut mysql_auto_inc_count = 0usize;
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
            match draft.dialect {
                Dialect::MySql84 => {
                    mysql_auto_inc_count += 1;
                    if mysql_auto_inc_count > 1 {
                        return Err(EngineError::new(
                            ErrorCategory::Syntax,
                            ExecutionPhase::Prepare,
                            KnownEffect::None,
                            false,
                            "MySQL 单表最多只允许 1 个 AUTO_INCREMENT 自增列。",
                            "请仅保留一个主键列的自增选项。",
                        ));
                    }
                    if !col.is_primary_key {
                        return Err(EngineError::new(
                            ErrorCategory::Syntax,
                            ExecutionPhase::Prepare,
                            KnownEffect::None,
                            false,
                            format!(
                                "MySQL 自增列 `{}` 必须为主键或索引列（建简单表时请同时勾选主键）。",
                                col.name
                            ),
                            "请为该列勾选 PK 主键，或取消自增选项。",
                        ));
                    }
                }
                Dialect::Postgres17 => {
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
                }
            }
        }
        if col.is_primary_key {
            pk_cols.push(col.name.clone());
        }

        // Primary keys and identity/auto_increment columns MUST always be NOT NULL (PG rejects `NULL GENERATED ...`).
        let nullable_clause =
            if col.nullable && !col.is_primary_key && !col.auto_increment_or_identity {
                " NULL"
            } else {
                " NOT NULL"
            };

        match draft.dialect {
            Dialect::MySql84 => {
                let def_clause = if col.auto_increment_or_identity {
                    String::new()
                } else {
                    format_default_clause(Dialect::MySql84, data_type, &col.default_value)
                };
                let auto_clause = if col.auto_increment_or_identity {
                    " AUTO_INCREMENT"
                } else {
                    ""
                };
                let comment_clause = col
                    .comment
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|c| format!(" COMMENT {}", quote_sql_string(c)))
                    .unwrap_or_default();
                col_defs.push(format!(
                    "  {} {data_type}{nullable_clause}{def_clause}{auto_clause}{comment_clause}",
                    quote_mysql(&col.name)
                ));
            }
            Dialect::Postgres17 => {
                let identity_or_def = if col.auto_increment_or_identity {
                    " GENERATED BY DEFAULT AS IDENTITY".to_owned()
                } else {
                    format_default_clause(Dialect::Postgres17, data_type, &col.default_value)
                };
                col_defs.push(format!(
                    "  {} {data_type}{nullable_clause}{identity_or_def}",
                    quote_pg(&col.name)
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
                            quote_pg(&col.name),
                            quote_sql_string(c)
                        ),
                    ));
                }
            }
        }
    }

    if !pk_cols.is_empty() {
        let quoted_pks: Vec<String> = pk_cols
            .iter()
            .map(|c| match draft.dialect {
                Dialect::MySql84 => quote_mysql(c),
                Dialect::Postgres17 => quote_pg(c),
            })
            .collect();
        col_defs.push(format!("  PRIMARY KEY ({})", quoted_pks.join(", ")));
    }

    let create_sql = match draft.dialect {
        Dialect::MySql84 => {
            let engine = match draft
                .engine
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => validate_mysql_token(raw, "engine")?,
                None => "InnoDB".to_owned(),
            };
            let charset = match draft
                .charset
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => validate_mysql_token(raw, "charset")?,
                None => "utf8mb4".to_owned(),
            };
            let mut tail = format!("ENGINE={engine} DEFAULT CHARSET={charset}");
            if let Some(raw_col) = draft
                .collation
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let collation = validate_mysql_token(raw_col, "collation")?;
                tail.push_str(&format!(" COLLATE={collation}"));
            }
            if let Some(c) = draft
                .comment
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                tail.push_str(&format!(" COMMENT={}", quote_sql_string(c)));
            }
            format!("CREATE TABLE {tbl} (\n{}\n) {tail}", col_defs.join(",\n"))
        }
        Dialect::Postgres17 => {
            format!("CREATE TABLE {tbl} (\n{}\n)", col_defs.join(",\n"))
        }
    };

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

    if draft.dialect == Dialect::Postgres17 {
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
    }

    let combined_sql = steps
        .iter()
        .map(|s| format!("{};", s.sql))
        .collect::<Vec<_>>()
        .join("\n");

    let eligibility = if safety_profile == SafetyProfile::ReadOnlyGuard {
        DdlExecutionEligibility::BlockedByPolicy
    } else {
        DdlExecutionEligibility::DirectLowRisk
    };

    let transaction_notice = match draft.dialect {
        Dialect::MySql84 => "MySQL DDL 会触发隐式提交，执行后不可回滚。".to_owned(),
        Dialect::Postgres17 => {
            "PostgreSQL 建表与注释将在单个短事务内原子执行，任一步失败将整体回滚。".to_owned()
        }
    };

    Ok(SingleTableDdlPlan {
        plan_id: format!("plan_{}", ulid::Ulid::new()),
        target: draft.target.clone(),
        post_apply_target: draft.target.clone(),
        dialect: draft.dialect,
        base_snapshot_revision: 0,
        base_schema_digest: CREATE_TABLE_BASE_DIGEST.to_owned(),
        overall_risk: SchemaRiskLevel::Low,
        eligibility,
        transaction_notice,
        steps,
        combined_sql,
        uncovered_warnings: Vec::new(),
    })
}
