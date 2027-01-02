use tableray_domain::{
    ColumnDefaultKind, CompiledDdlSteps, CreateTableDraft, DdlPlanStep, DdlStepTargetKind,
    DialectDdlPlanner, DraftAddColumn, DraftAddIndex, DraftAlterColumn, EngineError,
    EngineFeatureFlags, EngineKind, ErrorCategory, ExecutionPhase, IndexKind, IndexSortDirection,
    KnownEffect, SchemaRiskLevel, ServerVersion, TableSchemaDraft, TableSchemaSnapshot,
    format_column_default_clause, quote_pg_ident, validate_sql_identifier,
};

/// Pure, I/O-free SQLite single-table DDL compiler (`ADR-0014`, `ADR-0015`, `ME2-03`).
#[derive(Debug, Default, Clone, Copy)]
pub struct SqliteDdlPlanner;

impl DialectDdlPlanner for SqliteDdlPlanner {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::Sqlite
    }

    fn supports_transactional_ddl(&self) -> bool {
        true
    }

    fn compile_alter_table_steps(
        &self,
        _snapshot: Option<&TableSchemaSnapshot>,
        draft: &TableSchemaDraft,
        server_version: Option<&ServerVersion>,
        _features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError> {
        let db = effective_db(&draft.target.database);
        let tbl = qualified_table(db, &draft.target.object_name);
        let mut steps: Vec<DdlPlanStep> = Vec::new();
        let mut warnings: Vec<String> = Vec::new();
        let mut step_index: u32 = 0;
        let mut post_apply_target = draft.target.clone();

        let supports_drop_column = server_version
            .map(|v| (v.major, v.minor) >= (3, 35))
            .unwrap_or(true);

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
                    "请为新增列填写有效的 SQLite 数据类型（如 INTEGER / TEXT / REAL / BLOB）。",
                ));
            }
            let is_not_null_no_default =
                !col.nullable && matches!(col.default_value, ColumnDefaultKind::None);
            let (risk, req_confirm, risk_reason) = if is_not_null_no_default {
                (
                    SchemaRiskLevel::Medium,
                    true,
                    Some("SQLite 新增 NOT NULL 列在表非空时必须指定默认值。".to_owned()),
                )
            } else {
                (SchemaRiskLevel::Low, false, None)
            };
            steps.push(DdlPlanStep {
                step_index,
                target_kind: DdlStepTargetKind::AddColumn,
                target_name: col.name.clone(),
                summary: format!("新增列 {} ({data_type})", col.name),
                sql: emit_add_column_sql(&tbl, col)?,
                risk_level: risk,
                requires_confirmation: req_confirm,
                requires_non_tx: false,
                risk_reason,
            });
            step_index += 1;
        }

        // 2. Alter columns (SQLite supports RENAME COLUMN natively; type/nullability/default require 12-step rebuild)
        for col in &draft.alter_columns {
            validate_sql_identifier(&col.original_name, "column")?;
            validate_sql_identifier(&col.new_name, "column")?;
            let renamed = col.original_name != col.new_name;
            let structural_change = col.data_type_changed
                || col.nullable_changed
                || col.default_changed
                || col.is_generated_column;

            if renamed && !structural_change {
                steps.push(DdlPlanStep {
                    step_index,
                    target_kind: DdlStepTargetKind::AlterColumn,
                    target_name: col.original_name.clone(),
                    summary: format!("重命名列 {} → {}", col.original_name, col.new_name),
                    sql: format!(
                        "ALTER TABLE {tbl} RENAME COLUMN {} TO {};",
                        quote_pg_ident(&col.original_name),
                        quote_pg_ident(&col.new_name)
                    ),
                    risk_level: SchemaRiskLevel::Medium,
                    requires_confirmation: true,
                    requires_non_tx: false,
                    risk_reason: Some("重命名列可能影响引用该列的视图、触发器或查询。".to_owned()),
                });
                step_index += 1;
            } else if structural_change {
                warnings.push(format!(
                    "SQLite 不支持原位修改列 `{}` 的类型/可空性/默认值，需要 12 步建新表迁移重建，请审阅预览 SQL 后在 SQL 编辑器执行。",
                    col.original_name
                ));
                steps.push(DdlPlanStep {
                    step_index,
                    target_kind: DdlStepTargetKind::AlterColumn,
                    target_name: col.original_name.clone(),
                    summary: format!("修改列 {}（需 12 步重建表，仅计划预览）", col.original_name),
                    sql: build_sqlite_rebuild_preview_comment(&tbl, col),
                    risk_level: SchemaRiskLevel::High,
                    requires_confirmation: true,
                    requires_non_tx: true,
                    risk_reason: Some(
                        "SQLite 引擎不支持 ALTER COLUMN 修改类型或约束，须采用 12 步重建表流程。"
                            .to_owned(),
                    ),
                });
                step_index += 1;
            }
        }

        // 3. Drop indexes
        for idx_name in &draft.drop_indexes {
            validate_sql_identifier(idx_name, "index")?;
            steps.push(DdlPlanStep {
                step_index,
                target_kind: DdlStepTargetKind::DropIndex,
                target_name: idx_name.clone(),
                summary: format!("删除索引 {idx_name}"),
                sql: format!(
                    "DROP INDEX {}.{};",
                    quote_pg_ident(db),
                    quote_pg_ident(idx_name)
                ),
                risk_level: SchemaRiskLevel::Medium,
                requires_confirmation: true,
                requires_non_tx: false,
                risk_reason: Some("删除索引可能影响依赖该索引的查询性能。".to_owned()),
            });
            step_index += 1;
        }

        // 4. Add indexes
        for idx in &draft.add_indexes {
            steps.push(emit_add_index_step(
                db,
                &draft.target.object_name,
                idx,
                step_index,
            )?);
            step_index += 1;
        }

        // 5. Drop columns
        for col_name in &draft.drop_columns {
            validate_sql_identifier(col_name, "column")?;
            if !supports_drop_column {
                warnings.push(format!(
                    "当前 SQLite 版本低于 3.35，不支持直接 DROP COLUMN `{col_name}`。"
                ));
            }
            steps.push(DdlPlanStep {
                step_index,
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
                risk_reason: Some(
                    "删除列将永久移除该列数据；若列被主键、唯一索引或触发器引用，SQLite 将拒绝执行。"
                        .to_owned(),
                ),
            });
            step_index += 1;
        }

        // 6. Rename table (executed last so previous steps target original name)
        if let Some(alter_tbl) = &draft.alter_table
            && let Some(new_name) = alter_tbl
                .new_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != draft.target.object_name)
        {
            validate_sql_identifier(new_name, "table")?;
            steps.push(DdlPlanStep {
                step_index,
                target_kind: DdlStepTargetKind::AlterTable,
                target_name: new_name.to_owned(),
                summary: format!("重命名表 {} → {new_name}", draft.target.object_name),
                sql: format!("ALTER TABLE {tbl} RENAME TO {};", quote_pg_ident(new_name)),
                risk_level: SchemaRiskLevel::Medium,
                requires_confirmation: true,
                requires_non_tx: false,
                risk_reason: Some("重命名表会同步更新引用，但可能影响外部 SQL 脚本。".to_owned()),
            });
            post_apply_target.object_name = new_name.to_owned();
        }

        Ok(CompiledDdlSteps {
            steps,
            post_apply_target,
            transaction_notice:
                "SQLite 原生支持事务性 DDL：所有安全步骤将在单个事务中原子执行，失败时整体回滚。"
                    .to_owned(),
            warnings,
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
                "请先添加至少一个表列定义。",
            ));
        }

        let db = effective_db(&draft.target.database);
        let tbl = qualified_table(db, &draft.target.object_name);
        let pk_cols: Vec<&str> = draft
            .columns
            .iter()
            .filter(|c| c.is_primary_key)
            .map(|c| c.name.as_str())
            .collect();
        let single_autoinc_pk = pk_cols.len() == 1
            && draft
                .columns
                .iter()
                .any(|c| c.is_primary_key && c.auto_increment_or_identity);

        let mut col_defs: Vec<String> = Vec::with_capacity(draft.columns.len() + 1);
        for col in &draft.columns {
            validate_sql_identifier(&col.name, "column")?;
            let mut def = format!("{} {}", quote_pg_ident(&col.name), col.data_type.trim());
            if single_autoinc_pk && col.is_primary_key && col.auto_increment_or_identity {
                def.push_str(" PRIMARY KEY AUTOINCREMENT");
            } else {
                if !col.nullable {
                    def.push_str(" NOT NULL");
                }
                let default_clause = format_column_default_clause(
                    EngineKind::Sqlite,
                    &col.data_type,
                    &col.default_value,
                );
                def.push_str(&default_clause);
            }
            col_defs.push(def);
        }

        if !pk_cols.is_empty() && !single_autoinc_pk {
            let quoted: Vec<String> = pk_cols.iter().map(|c| quote_pg_ident(c)).collect();
            col_defs.push(format!("PRIMARY KEY ({})", quoted.join(", ")));
        }

        let sql = format!("CREATE TABLE {tbl} (\n  {}\n);", col_defs.join(",\n  "));
        Ok(CompiledDdlSteps {
            steps: vec![DdlPlanStep {
                step_index: 0,
                target_kind: DdlStepTargetKind::CreateTable,
                target_name: draft.target.object_name.clone(),
                summary: format!("新建 SQLite 表 {}", draft.target.object_name),
                sql,
                risk_level: SchemaRiskLevel::Low,
                requires_confirmation: false,
                requires_non_tx: false,
                risk_reason: None,
            }],
            post_apply_target: draft.target.clone(),
            transaction_notice: "SQLite 建表语句将在事务中原子执行。".to_owned(),
            warnings: Vec::new(),
        })
    }
}

fn effective_db(db: &str) -> &str {
    let trimmed = db.trim();
    if trimmed.is_empty() { "main" } else { trimmed }
}

fn qualified_table(db: &str, table: &str) -> String {
    format!("{}.{}", quote_pg_ident(db), quote_pg_ident(table))
}

fn emit_add_column_sql(tbl: &str, col: &DraftAddColumn) -> Result<String, EngineError> {
    let mut clause = format!(
        "ALTER TABLE {tbl} ADD COLUMN {} {}",
        quote_pg_ident(&col.name),
        col.data_type.trim()
    );
    if !col.nullable {
        clause.push_str(" NOT NULL");
    }
    clause.push_str(&format_column_default_clause(
        EngineKind::Sqlite,
        &col.data_type,
        &col.default_value,
    ));
    clause.push(';');
    Ok(clause)
}

fn emit_add_index_step(
    db: &str,
    table_name: &str,
    idx: &DraftAddIndex,
    step_index: u32,
) -> Result<DdlPlanStep, EngineError> {
    validate_sql_identifier(&idx.name, "index")?;
    if idx.key_parts.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Syntax,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("索引 `{}` 至少需要选择一个键列。", idx.name),
            "请为新索引指定至少一列。",
        ));
    }
    let unique_kw = match idx.kind {
        IndexKind::Unique => "UNIQUE ",
        IndexKind::Regular => "",
        other => {
            return Err(EngineError::new(
                ErrorCategory::Syntax,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("SQLite 单表设计器不支持直接创建 {:?} 类型索引。", other),
                "请使用普通 INDEX 或 UNIQUE INDEX。",
            ));
        }
    };
    let mut parts = Vec::with_capacity(idx.key_parts.len());
    for kp in &idx.key_parts {
        validate_sql_identifier(&kp.column_name, "column")?;
        let dir = match kp.direction {
            IndexSortDirection::Asc => "",
            IndexSortDirection::Desc => " DESC",
        };
        parts.push(format!("{}{dir}", quote_pg_ident(&kp.column_name)));
    }
    let sql = format!(
        "CREATE {unique_kw}INDEX {}.{} ON {} ({});",
        quote_pg_ident(db),
        quote_pg_ident(&idx.name),
        quote_pg_ident(table_name),
        parts.join(", ")
    );
    Ok(DdlPlanStep {
        step_index,
        target_kind: DdlStepTargetKind::AddIndex,
        target_name: idx.name.clone(),
        summary: format!("新增索引 {}", idx.name),
        sql,
        risk_level: SchemaRiskLevel::Low,
        requires_confirmation: false,
        requires_non_tx: false,
        risk_reason: None,
    })
}

fn build_sqlite_rebuild_preview_comment(tbl: &str, col: &DraftAlterColumn) -> String {
    format!(
        "-- SQLite 12 步建新表重建预览（修改列 {} -> {} {} {}）\n\
         -- 1. PRAGMA foreign_keys = OFF;\n\
         -- 2. BEGIN TRANSACTION;\n\
         -- 3. CREATE TABLE __tableray_rebuild_tmp (...); -- 将列 {} 调整为新定义\n\
         -- 4. INSERT INTO __tableray_rebuild_tmp SELECT ... FROM {tbl};\n\
         -- 5. DROP TABLE {tbl};\n\
         -- 6. ALTER TABLE __tableray_rebuild_tmp RENAME TO ...;\n\
         -- 7. 重建原索引、触发器与视图，执行 PRAGMA foreign_key_check;\n\
         -- 8. COMMIT;\n\
         -- 9. PRAGMA foreign_keys = ON;",
        col.original_name,
        col.new_name,
        col.data_type,
        if col.nullable { "NULL" } else { "NOT NULL" },
        col.original_name
    )
}
