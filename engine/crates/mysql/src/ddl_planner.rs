use std::collections::HashSet;

use tableray_domain::{
    ColumnDefaultKind, ColumnPosition, CompiledDdlSteps, CreateTableDraft, DdlPlanStep,
    DdlStepTargetKind, DialectDdlPlanner, DraftAddColumn, DraftAddIndex, DraftAlterColumn,
    DraftAlterTable, EngineError, EngineFeatureFlags, EngineKind, ErrorCategory, ExecutionPhase,
    IndexKind, IndexSortDirection, KnownEffect, SchemaRiskLevel, ServerVersion, TableSchemaDraft,
    TableSchemaSnapshot, format_column_default_clause, quote_mysql_ident, quote_sql_string,
    validate_dialect_token, validate_sql_identifier,
};

/// Pure, I/O-free MySQL single-table DDL compiler (`ADR-0014`).
#[derive(Debug, Default, Clone, Copy)]
pub struct MySqlDdlPlanner;

impl DialectDdlPlanner for MySqlDdlPlanner {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::MySql
    }

    fn supports_transactional_ddl(&self) -> bool {
        false
    }

    fn compile_alter_table_steps(
        &self,
        _snapshot: Option<&TableSchemaSnapshot>,
        draft: &TableSchemaDraft,
        server_version: Option<&ServerVersion>,
        features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError> {
        let tbl = qualified_table(&draft.target.database, &draft.target.object_name);
        let mut steps: Vec<DdlPlanStep> = Vec::new();
        let mut warnings: Vec<String> = Vec::new();
        let mut step_index: u32 = 0;
        let mut post_apply_target = draft.target.clone();

        let is_legacy_57 = server_version.is_some_and(|v| (v.major, v.minor) == (5, 7))
            || features.is_some_and(|f| !f.supports_expression_indexes);

        if let Some(alter_tbl) = &draft.alter_table {
            append_table_property_steps(
                &tbl,
                &draft.target.object_name,
                alter_tbl,
                is_legacy_57,
                &mut steps,
                &mut warnings,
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
            if is_legacy_57 {
                warn_mysql_57_column_options(
                    &col.name,
                    &col.default_value,
                    col.collation.as_deref(),
                    &mut warnings,
                );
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

            let sql = emit_add_column_sql(&tbl, col)?;
            steps.push(DdlPlanStep {
                step_index,
                target_kind: DdlStepTargetKind::AddColumn,
                target_name: col.name.clone(),
                summary: format!("新增列 {} ({})", col.name, data_type),
                sql,
                risk_level: risk,
                requires_confirmation,
                requires_non_tx: false,
                risk_reason,
            });
            step_index += 1;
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
            if is_legacy_57 {
                warn_mysql_57_column_options(
                    &col.new_name,
                    &col.default_value,
                    col.collation.as_deref(),
                    &mut warnings,
                );
            }

            let (risk, requires_confirmation, risk_reason) = classify_alter_column_risk(col);
            let sql = emit_alter_column_sql(&tbl, col);
            steps.push(DdlPlanStep {
                step_index,
                target_kind: DdlStepTargetKind::AlterColumn,
                target_name: col.original_name.clone(),
                summary: summarize_alter_column(col, data_type),
                sql,
                risk_level: risk,
                requires_confirmation,
                requires_non_tx: false,
                risk_reason,
            });
            step_index += 1;
        }

        // 3. Drop columns
        for col_name in &draft.drop_columns {
            validate_sql_identifier(col_name, "column")?;
            steps.push(DdlPlanStep {
                step_index,
                target_kind: DdlStepTargetKind::DropColumn,
                target_name: col_name.clone(),
                summary: format!("删除列 {col_name}"),
                sql: format!(
                    "ALTER TABLE {tbl} DROP COLUMN {}",
                    quote_mysql_ident(col_name)
                ),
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
            if is_legacy_57
                && idx
                    .key_parts
                    .iter()
                    .any(|kp| kp.direction == IndexSortDirection::Desc)
            {
                warnings.push(format!(
                    "MySQL 5.7 会忽略索引 `{}` 中的 DESC 排序方向（自 MySQL 8.0 起才真正支持降序索引）。",
                    idx.name
                ));
            }

            let method_upper = idx.method.trim().to_ascii_uppercase();
            let is_standard_method = method_upper.is_empty() || method_upper == "BTREE";
            let is_standard_kind = matches!(idx.kind, IndexKind::Regular);
            let is_low_risk = is_standard_kind && is_standard_method && !idx.concurrently;
            let (risk, requires_confirmation, risk_reason) = if is_low_risk {
                (SchemaRiskLevel::Low, false, None)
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

            let sql = emit_add_index_sql(&tbl, idx);
            steps.push(DdlPlanStep {
                step_index,
                target_kind: DdlStepTargetKind::AddIndex,
                target_name: idx.name.clone(),
                summary: format!("新增索引 {}", idx.name),
                sql,
                risk_level: risk,
                requires_confirmation,
                requires_non_tx: false,
                risk_reason,
            });
            step_index += 1;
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
                    "ALTER TABLE {tbl} DROP INDEX {}",
                    quote_mysql_ident(idx_name)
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
            let sql = format!(
                "RENAME TABLE {}.{} TO {}.{}",
                quote_mysql_ident(&draft.target.database),
                quote_mysql_ident(&draft.target.object_name),
                quote_mysql_ident(&draft.target.database),
                quote_mysql_ident(new_name)
            );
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

        Ok(CompiledDdlSteps {
            steps,
            post_apply_target,
            transaction_notice: "MySQL DDL 会隐式提交且无法回滚，执行前请仔细核对目标环境与表名。"
                .to_owned(),
            warnings,
        })
    }

    fn compile_create_table_steps(
        &self,
        draft: &CreateTableDraft,
        server_version: Option<&ServerVersion>,
        features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError> {
        let mut seen_cols = HashSet::new();
        let mut pk_cols: Vec<String> = Vec::new();
        let mut col_defs: Vec<String> = Vec::with_capacity(draft.columns.len());
        let mut warnings: Vec<String> = Vec::new();

        let is_legacy_57 = server_version.is_some_and(|v| (v.major, v.minor) == (5, 7))
            || features.is_some_and(|f| !f.supports_expression_indexes);
        let tbl = qualified_table(&draft.target.database, &draft.target.object_name);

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
            if is_legacy_57 {
                warn_mysql_57_column_options(&col.name, &col.default_value, None, &mut warnings);
            }
            if col.auto_increment_or_identity {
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
            if col.is_primary_key {
                pk_cols.push(col.name.clone());
            }

            let nullable_clause =
                if col.nullable && !col.is_primary_key && !col.auto_increment_or_identity {
                    " NULL"
                } else {
                    " NOT NULL"
                };
            let def_clause = if col.auto_increment_or_identity {
                String::new()
            } else {
                format_column_default_clause(EngineKind::MySql, data_type, &col.default_value)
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
                quote_mysql_ident(&col.name)
            ));
        }

        if !pk_cols.is_empty() {
            let quoted_pks: Vec<String> = pk_cols.iter().map(|c| quote_mysql_ident(c)).collect();
            col_defs.push(format!("  PRIMARY KEY ({})", quoted_pks.join(", ")));
        }

        let engine = match draft
            .engine
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => validate_dialect_token(raw, "engine")?,
            None => "InnoDB".to_owned(),
        };
        let charset = match draft
            .charset
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => validate_dialect_token(raw, "charset")?,
            None => "utf8mb4".to_owned(),
        };
        let mut tail = format!("ENGINE={engine} DEFAULT CHARSET={charset}");
        if let Some(raw_col) = draft
            .collation
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let collation = validate_dialect_token(raw_col, "collation")?;
            if is_legacy_57 && collation.to_ascii_lowercase().contains("0900") {
                warnings.push(format!(
                    "MySQL 5.7 不支持 `{collation}` 排序规则（建议使用 `utf8mb4_unicode_ci` 或 `utf8mb4_general_ci`）。"
                ));
            }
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
        let create_sql = format!("CREATE TABLE {tbl} (\n{}\n) {tail}", col_defs.join(",\n"));

        let steps = vec![DdlPlanStep {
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

        Ok(CompiledDdlSteps {
            steps,
            post_apply_target: draft.target.clone(),
            transaction_notice: "MySQL DDL 会触发隐式提交，执行后不可回滚。".to_owned(),
            warnings,
        })
    }
}

fn qualified_table(database: &str, table: &str) -> String {
    format!(
        "{}.{}",
        quote_mysql_ident(database),
        quote_mysql_ident(table)
    )
}

fn warn_mysql_57_column_options(
    col_name: &str,
    default_value: &ColumnDefaultKind,
    collation: Option<&str>,
    warnings: &mut Vec<String>,
) {
    if let ColumnDefaultKind::Expression(expr) = default_value {
        let upper = expr.trim().to_ascii_uppercase();
        if upper != "CURRENT_TIMESTAMP" && !upper.starts_with("CURRENT_TIMESTAMP(") {
            warnings.push(format!(
                "MySQL 5.7 不支持列 `{col_name}` 的表达式默认值 `{expr}`（仅支持 MySQL 8.0.13+）。"
            ));
        }
    }
    if let Some(co) = collation
        && co.to_ascii_lowercase().contains("0900")
    {
        warnings.push(format!(
            "MySQL 5.7 不支持列 `{col_name}` 的排序规则 `{co}`（建议改用 `utf8mb4_unicode_ci`）。"
        ));
    }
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

fn emit_add_column_sql(tbl: &str, col: &DraftAddColumn) -> Result<String, EngineError> {
    let data_type = col.data_type.trim();
    let mut sql = format!(
        "ALTER TABLE {tbl} ADD COLUMN {} {data_type}",
        quote_mysql_ident(&col.name)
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
        sql.push_str(&format_column_default_clause(
            EngineKind::MySql,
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
            sql.push_str(&format!(" AFTER {}", quote_mysql_ident(after_col)));
        }
    }
    Ok(sql)
}

fn emit_alter_column_sql(tbl: &str, col: &DraftAlterColumn) -> String {
    let data_type = col.data_type.trim();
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
            ColumnDefaultKind::None | ColumnDefaultKind::Null | ColumnDefaultKind::Literal(_)
        );
    if is_only_simple_default_change {
        let col_q = quote_mysql_ident(&col.original_name);
        return match &col.default_value {
            ColumnDefaultKind::None => {
                format!("ALTER TABLE {tbl} ALTER COLUMN {col_q} DROP DEFAULT")
            }
            def => {
                let clause = format_column_default_clause(EngineKind::MySql, data_type, def);
                let expr = clause.trim_start_matches(" DEFAULT ");
                format!("ALTER TABLE {tbl} ALTER COLUMN {col_q} SET DEFAULT {expr}")
            }
        };
    }

    let mut sql = if col.original_name != col.new_name {
        format!(
            "ALTER TABLE {tbl} CHANGE COLUMN {} {} {data_type}",
            quote_mysql_ident(&col.original_name),
            quote_mysql_ident(&col.new_name)
        )
    } else {
        format!(
            "ALTER TABLE {tbl} MODIFY COLUMN {} {data_type}",
            quote_mysql_ident(&col.original_name)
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
        sql.push_str(&format_column_default_clause(
            EngineKind::MySql,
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
    sql
}

fn emit_add_index_sql(tbl: &str, idx: &DraftAddIndex) -> String {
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
            let mut s = quote_mysql_ident(&kp.column_name);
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
        quote_mysql_ident(&idx.name),
        parts.join(", ")
    );
    let method = idx.method.trim().to_ascii_uppercase();
    if !method.is_empty() && !matches!(idx.kind, IndexKind::Fulltext | IndexKind::Spatial) {
        sql.push_str(&format!(" USING {method}"));
    }
    if let Some(comment) = idx.comment.as_deref().filter(|c| !c.is_empty()) {
        sql.push_str(&format!(" COMMENT {}", quote_sql_string(comment)));
    }
    sql
}

fn append_table_property_steps(
    tbl: &str,
    tbl_name: &str,
    alter: &DraftAlterTable,
    is_legacy_57: bool,
    steps: &mut Vec<DdlPlanStep>,
    warnings: &mut Vec<String>,
    step_index: &mut u32,
) -> Result<(), EngineError> {
    if alter.comment_changed {
        let text = alter.comment.as_deref().unwrap_or("");
        steps.push(DdlPlanStep {
            step_index: *step_index,
            target_kind: DdlStepTargetKind::AlterTable,
            target_name: tbl_name.to_owned(),
            summary: if text.is_empty() {
                "清空表注释".to_owned()
            } else {
                "修改表注释".to_owned()
            },
            sql: format!("ALTER TABLE {tbl} COMMENT = {}", quote_sql_string(text)),
            risk_level: SchemaRiskLevel::Low,
            requires_confirmation: false,
            requires_non_tx: false,
            risk_reason: None,
        });
        *step_index += 1;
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
            Some(v) => Some(validate_dialect_token(v, "charset")?),
            None => None,
        };
        let co = match collation {
            Some(v) => {
                let checked = validate_dialect_token(v, "collation")?;
                if is_legacy_57 && checked.to_ascii_lowercase().contains("0900") {
                    warnings.push(format!(
                        "MySQL 5.7 不支持 `{checked}` 排序规则（建议改用 `utf8mb4_unicode_ci`）。"
                    ));
                }
                Some(checked)
            }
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
            warnings.push(
                "CONVERT TO CHARACTER SET 会重建并转换已有字符串列数据，可能产生锁表与字符截断风险。"
                    .to_owned(),
            );
            steps.push(DdlPlanStep {
                step_index: *step_index,
                target_kind: DdlStepTargetKind::AlterTable,
                target_name: tbl_name.to_owned(),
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
                target_name: tbl_name.to_owned(),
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
        let engine = validate_dialect_token(raw_engine, "engine")?;
        steps.push(DdlPlanStep {
            step_index: *step_index,
            target_kind: DdlStepTargetKind::AlterTable,
            target_name: tbl_name.to_owned(),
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
        let rf = validate_dialect_token(raw_rf, "row_format")?.to_ascii_uppercase();
        steps.push(DdlPlanStep {
            step_index: *step_index,
            target_kind: DdlStepTargetKind::AlterTable,
            target_name: tbl_name.to_owned(),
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
            target_name: tbl_name.to_owned(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::{
        ConnectionId, DraftCreateColumn, DraftIndexKeyPart, ObjectIdentity, ObjectType,
        parse_server_version, probe_support_tier_and_features,
    };

    fn sample_target() -> ObjectIdentity {
        ObjectIdentity {
            connection_id: ConnectionId("conn_test".to_owned()),
            config_revision: 1,
            account_context: "dev".to_owned(),
            database: "sales_dev".to_owned(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        }
    }

    #[test]
    fn mysql_add_column_index_and_alter_default_emit_exact_sql() {
        let planner = MySqlDdlPlanner;
        let draft = TableSchemaDraft {
            target: sample_target(),
            engine_kind: EngineKind::MySql,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            alter_table: None,
            add_columns: vec![DraftAddColumn {
                name: "remark".to_owned(),
                data_type: "varchar(255)".to_owned(),
                nullable: true,
                default_value: ColumnDefaultKind::Null,
                auto_increment_or_identity: false,
                charset: None,
                collation: None,
                comment: Some("订单备注".to_owned()),
                position: ColumnPosition::After("status".to_owned()),
            }],
            alter_columns: vec![DraftAlterColumn {
                original_name: "status".to_owned(),
                new_name: "status".to_owned(),
                data_type: "varchar(32)".to_owned(),
                nullable: false,
                default_value: ColumnDefaultKind::Literal("1".to_owned()),
                charset: None,
                collation: None,
                comment: None,
                data_type_changed: false,
                nullable_changed: false,
                default_changed: true,
                comment_changed: false,
                charset_or_collation_changed: false,
                preserve_auto_increment: false,
                preserve_on_update: None,
                is_generated_column: false,
            }],
            drop_columns: Vec::new(),
            add_indexes: vec![DraftAddIndex {
                name: "idx_orders_status_remark".to_owned(),
                kind: IndexKind::Regular,
                method: "BTREE".to_owned(),
                key_parts: vec![
                    DraftIndexKeyPart {
                        column_name: "status".to_owned(),
                        direction: IndexSortDirection::Asc,
                        prefix_length: None,
                    },
                    DraftIndexKeyPart {
                        column_name: "remark".to_owned(),
                        direction: IndexSortDirection::Desc,
                        prefix_length: Some(32),
                    },
                ],
                comment: None,
                concurrently: false,
            }],
            drop_indexes: Vec::new(),
        };

        let compiled = planner
            .compile_alter_table_steps(None, &draft, None, None)
            .expect("compile");
        assert_eq!(compiled.steps.len(), 3);
        assert!(compiled.steps[0].sql.contains(
            "ADD COLUMN `remark` varchar(255) NULL DEFAULT NULL COMMENT '订单备注' AFTER `status`"
        ));
        assert_eq!(
            compiled.steps[1].sql,
            "ALTER TABLE `sales_dev`.`orders` ALTER COLUMN `status` SET DEFAULT '1'"
        );
        assert!(compiled.steps[2].sql.contains(
            "ADD INDEX `idx_orders_status_remark` (`status`, `remark`(32) DESC) USING BTREE"
        ));

        // MySQL 5.7 feature-flag warning on DESC index & 0900 collation.
        let v57 = parse_server_version(EngineKind::MySql, "5.7.44").unwrap();
        let (_, f57, _) = probe_support_tier_and_features(EngineKind::MySql, Some(&v57));
        let compiled_57 = planner
            .compile_alter_table_steps(None, &draft, Some(&v57), Some(&f57))
            .expect("compile 5.7");
        assert!(
            compiled_57
                .warnings
                .iter()
                .any(|w| w.contains("MySQL 5.7") && w.contains("DESC"))
        );
    }

    #[test]
    fn mysql_create_table_warns_on_0900_collation_in_mysql57() {
        let planner = MySqlDdlPlanner;
        let draft = CreateTableDraft {
            target: sample_target(),
            engine_kind: EngineKind::MySql,
            comment: Some("审计日志表".to_owned()),
            engine: Some("InnoDB".to_owned()),
            charset: Some("utf8mb4".to_owned()),
            collation: Some("utf8mb4_0900_ai_ci".to_owned()),
            columns: vec![DraftCreateColumn {
                name: "id".to_owned(),
                data_type: "bigint".to_owned(),
                nullable: false,
                is_primary_key: true,
                auto_increment_or_identity: true,
                default_value: ColumnDefaultKind::None,
                comment: Some("主键".to_owned()),
            }],
        };
        let v57 = parse_server_version(EngineKind::MySql, "5.7.44").unwrap();
        let (_, f57, _) = probe_support_tier_and_features(EngineKind::MySql, Some(&v57));
        let compiled = planner
            .compile_create_table_steps(&draft, Some(&v57), Some(&f57))
            .expect("create 5.7");
        assert!(compiled.steps[0].sql.contains("AUTO_INCREMENT"));
        assert!(
            compiled
                .warnings
                .iter()
                .any(|w| w.contains("utf8mb4_0900_ai_ci"))
        );
    }
}
