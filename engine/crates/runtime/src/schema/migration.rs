use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use tableray_domain::{
    CompareSide, DatabaseSchemaSnapshot, DialectNormalizer, DialectSqlEmitter, DialectSyntax,
    DiffSignificance, EngineError, ErrorCategory, ExecutionPhase, KnownEffect,
    MigrationAllowedAction, MigrationBundleMode, MigrationBundleReceipt, MigrationPlan,
    MigrationPlanRequest, MigrationRenderOptions, MigrationStep, MigrationStepPhase, PrecheckItem,
    RenameDecision, SchemaCompareOptions, SchemaDiffAction, SchemaDiffItem, SchemaRiskLevel,
    TableSchemaSnapshot, new_plan_id,
};

use crate::schema::compare::{
    build_add_column_diff_item, build_drop_column_diff_item, build_rename_column_diff_item,
    diff_snapshots, is_index_redundant_after_renames, table_match_key,
};

/// Deterministically prepares an immutable `PlanOnly` `MigrationPlan` from two snapshots
/// (`plan-m5.md §3.4`, `ADR-0012`).
pub fn prepare_migration_plan(
    desired: &DatabaseSchemaSnapshot,
    target: &DatabaseSchemaSnapshot,
    normalizer: &dyn DialectNormalizer,
    emitter: &dyn DialectSqlEmitter,
    syntax: &dyn DialectSyntax,
    request: &MigrationPlanRequest,
) -> Result<MigrationPlan, EngineError> {
    if emitter.engine_kind() != desired.endpoint.engine_kind {
        return Err(EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "注入的 DialectSqlEmitter（{}）与快照引擎（{}）不匹配。",
                emitter.engine_kind().as_slug(),
                desired.endpoint.engine_kind.as_slug()
            ),
            "请检查核心引擎初始化配置。",
        ));
    }

    // Always compute full diff first (without dropping metadata items prematurely so we can report
    // hidden/unselected items honestly), then apply metadata filter cleanly.
    let full_diff = diff_snapshots(
        desired,
        target,
        normalizer,
        syntax,
        &SchemaCompareOptions {
            filter_metadata_only: false,
        },
    )?;

    let match_by_name_only = !syntax.uses_schema_namespace()
        || matches!(
            (&desired.scope, &target.scope),
            (
                tableray_domain::SnapshotScopeKind::SingleSchema { .. },
                tableray_domain::SnapshotScopeKind::SingleSchema { .. }
            ) | (
                tableray_domain::SnapshotScopeKind::SingleTable { .. },
                tableray_domain::SnapshotScopeKind::SingleTable { .. }
            )
        );

    let desired_tables_by_key: BTreeMap<String, &TableSchemaSnapshot> = desired
        .tables
        .iter()
        .map(|t| (table_match_key(t, match_by_name_only), t))
        .collect();
    let target_tables_by_key: BTreeMap<String, &TableSchemaSnapshot> = target
        .tables
        .iter()
        .map(|t| (table_match_key(t, match_by_name_only), t))
        .collect();

    let selected_set: BTreeSet<&str> = request
        .selected_item_ids
        .iter()
        .map(String::as_str)
        .collect();

    let mut chosen_items: Vec<SchemaDiffItem> = Vec::new();
    let mut unselected_items: Vec<String> = Vec::new();
    let mut unresolved_renames: Vec<String> = Vec::new();
    // table_key -> (old_col -> new_col) for confirmed & selected RenameColumn decisions
    let mut confirmed_renames_by_table: BTreeMap<String, BTreeMap<String, String>> =
        BTreeMap::new();

    // 1. Resolve RenameCandidates strictly according to explicit user adjudication.
    for cand in &full_diff.rename_candidates {
        let decision = request
            .rename_decisions
            .get(&cand.candidate_id)
            .copied()
            .unwrap_or(RenameDecision::Unresolved);

        match decision {
            RenameDecision::Unresolved => {
                unresolved_renames.push(format!(
                    "{}: `{}` -> `{}`（未裁决，未纳入迁移脚本）",
                    cand.table_key, cand.old_column_name, cand.new_column_name
                ));
            }
            RenameDecision::RenameColumn => {
                let rename_item = build_rename_column_diff_item(cand);
                if selected_set.contains(cand.candidate_id.as_str())
                    || selected_set.contains(rename_item.diff_item_id.as_str())
                {
                    confirmed_renames_by_table
                        .entry(cand.table_key.clone())
                        .or_default()
                        .insert(cand.old_column_name.clone(), cand.new_column_name.clone());
                    chosen_items.push(rename_item);
                } else {
                    unselected_items.push(format!(
                        "[{}] {}（已裁决为改名但未勾选）",
                        cand.table_key, rename_item.summary
                    ));
                }
            }
            RenameDecision::SeparateDropAndAdd => {
                let add_item = build_add_column_diff_item(
                    &cand.table_key,
                    cand.schema_name.as_deref(),
                    &cand.table_name,
                    &cand.added_column,
                    &cand.added_normalized,
                );
                let drop_item = build_drop_column_diff_item(
                    &cand.table_key,
                    cand.schema_name.as_deref(),
                    &cand.table_name,
                    &cand.dropped_column,
                    &cand.dropped_normalized,
                );
                if selected_set.contains(add_item.diff_item_id.as_str()) {
                    chosen_items.push(add_item);
                } else {
                    unselected_items.push(format!(
                        "[{}] {}（拆分后未勾选）",
                        cand.table_key, add_item.summary
                    ));
                }
                if selected_set.contains(drop_item.diff_item_id.as_str()) {
                    chosen_items.push(drop_item);
                } else {
                    unselected_items.push(format!(
                        "[{}] {}（拆分后未勾选）",
                        cand.table_key, drop_item.summary
                    ));
                }
            }
        }
    }

    // 2. Partition regular diff items into selected vs unselected, skipping metadata-only items
    // when `filter_metadata_only` is active AND suppressing redundant index drops/rebuilds after
    // confirmed `RenameColumn` decisions (`plan-m5.md §3.3.1`).
    for item in full_diff.all_items() {
        if request.filter_metadata_only && item.significance == DiffSignificance::MetadataOnly {
            unselected_items.push(format!(
                "[{}] {}（已隐藏仅元数据差异）",
                item.table_key, item.summary
            ));
            continue;
        }

        // Check index redundancy after confirmed column renames on this table
        if matches!(
            &item.action,
            SchemaDiffAction::ModifyIndex { .. }
                | SchemaDiffAction::DropIndex { .. }
                | SchemaDiffAction::AddIndex { .. }
        ) && let Some(table_renames) = confirmed_renames_by_table.get(&item.table_key)
            && is_index_redundant_after_renames(
                desired_tables_by_key.get(&item.table_key).copied(),
                target_tables_by_key.get(&item.table_key).copied(),
                normalizer,
                table_renames,
                &item.object_name,
            )
        {
            continue;
        }

        if selected_set.contains(item.diff_item_id.as_str()) {
            chosen_items.push(item.clone());
        } else {
            unselected_items.push(format!("[{}] {}", item.table_key, item.summary));
        }
    }

    // 3. Sort chosen items deterministically by 9-phase dependency topology (`plan-m5.md §3.4.1`).
    chosen_items.sort_by(|a, b| {
        phase_for_action(&a.action)
            .cmp(&phase_for_action(&b.action))
            .then_with(|| a.table_key.cmp(&b.table_key))
            .then_with(|| action_tiebreak_key(a).cmp(&action_tiebreak_key(b)))
            .then_with(|| a.diff_item_id.cmp(&b.diff_item_id))
    });

    // 4. Emit deterministic SQL statements & read-only prechecks through `DialectSqlEmitter`.
    // For PG WholeDatabase mode, prepend `CREATE SCHEMA IF NOT EXISTS` for any new table whose schema
    // does not exist in target snapshot yet (`E-12`).
    let target_schema_override = target.endpoint.schema.as_deref();
    let existing_target_schemas: BTreeSet<&str> = target
        .tables
        .iter()
        .filter_map(|t| t.identity.schema.as_deref())
        .collect();
    let mut created_schemas: BTreeSet<String> = BTreeSet::new();

    let mut staged_steps: Vec<(
        MigrationStepPhase,
        String,
        u32,
        String,
        usize,
        MigrationStep,
    )> = Vec::new();
    let mut prechecks: Vec<PrecheckItem> = Vec::new();
    let mut overall_risk = SchemaRiskLevel::Low;
    let mut has_non_tx = false;

    for item in &chosen_items {
        if item.risk_level > overall_risk {
            overall_risk = item.risk_level;
        }
        if syntax.uses_schema_namespace()
            && target_schema_override.is_none()
            && matches!(item.action, SchemaDiffAction::CreateTable { .. })
            && let Some(schema_name) = item.schema_name.as_deref()
            && Some(schema_name) != syntax.default_schema_name()
            && !existing_target_schemas.contains(schema_name)
            && created_schemas.insert(schema_name.to_owned())
            && let Some(schema_sql) = syntax.create_schema_if_not_exists_sql(schema_name)
        {
            staged_steps.push((
                MigrationStepPhase::CreateTable,
                String::new(),
                0,
                format!("schema::create::{schema_name}"),
                0,
                MigrationStep {
                    step_index: 0,
                    phase: MigrationStepPhase::CreateTable,
                    diff_item_id: format!("schema::create::{schema_name}"),
                    table_key: schema_name.to_owned(),
                    object_name: schema_name.to_owned(),
                    summary: format!("确保目标 Schema \"{schema_name}\" 存在"),
                    sql: schema_sql,
                    risk_level: SchemaRiskLevel::Low,
                    requires_non_tx: false,
                    risk_reason: None,
                },
            ));
        }

        let default_phase = phase_for_action(&item.action);
        let (tiebreak_ord, _) = action_tiebreak_key(item);
        let emitted = emitter.emit_step_sql(
            &target.endpoint,
            target_schema_override,
            item,
            request.pg_index_concurrently,
        )?;
        for (sub_idx, stmt) in emitted.into_iter().enumerate() {
            if stmt.requires_non_tx {
                has_non_tx = true;
            }
            let effective_phase = stmt.phase_override.unwrap_or(default_phase);
            let risk_reason = match (&item.risk_reason, &stmt.risk_reason_extra) {
                (Some(a), Some(b)) => Some(format!("{a} {b}")),
                (Some(a), None) => Some(a.clone()),
                (None, Some(b)) => Some(b.clone()),
                (None, None) => None,
            };
            staged_steps.push((
                effective_phase,
                item.table_key.clone(),
                tiebreak_ord,
                item.diff_item_id.clone(),
                sub_idx,
                MigrationStep {
                    step_index: 0,
                    phase: effective_phase,
                    diff_item_id: item.diff_item_id.clone(),
                    table_key: item.table_key.clone(),
                    object_name: item.object_name.clone(),
                    summary: stmt.summary,
                    sql: stmt.sql,
                    risk_level: item.risk_level,
                    requires_non_tx: stmt.requires_non_tx,
                    risk_reason,
                },
            ));
        }

        let item_prechecks = emitter.emit_prechecks(&target.endpoint, target_schema_override, item);
        prechecks.extend(item_prechecks);
    }

    // Re-sort across effective phases so Phase 2 DropIndex from ModifyIndex always runs BEFORE
    // Phase 5 AlterColumn and Phase 7 AddIndex runs AFTER (`E-07`).
    staged_steps.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
            .then_with(|| a.3.cmp(&b.3))
            .then_with(|| a.4.cmp(&b.4))
    });
    let steps: Vec<MigrationStep> = staged_steps
        .into_iter()
        .enumerate()
        .map(|(idx, (_, _, _, _, _, mut step))| {
            step.step_index = idx as u32;
            step
        })
        .collect();

    unselected_items.sort();
    unresolved_renames.sort();

    let transaction_notice = emitter.transaction_notice(has_non_tx);
    let created_at = current_utc_rfc3339();

    let mut plan = MigrationPlan {
        plan_id: new_plan_id(),
        allowed_action: MigrationAllowedAction::ExportOnly,
        binding_mode: request.binding_mode,
        engine_kind: desired.endpoint.engine_kind,
        desired_endpoint: desired.endpoint.clone(),
        target_endpoint: target.endpoint.clone(),
        desired_display: desired.display.clone(),
        target_display: target.display.clone(),
        desired_snapshot_id: desired.snapshot_id.clone(),
        target_snapshot_id: target.snapshot_id.clone(),
        desired_snapshot_revision: desired.snapshot_revision,
        target_snapshot_revision: target.snapshot_revision,
        overall_risk,
        transaction_notice,
        steps,
        prechecks,
        unselected_items,
        unresolved_renames,
        uncovered_items: full_diff.unsupported_or_uncovered,
        permission_gaps: full_diff.permission_gaps,
        compatibility_warnings: full_diff.compatibility_warnings,
        target_db_use_hint: syntax.migration_target_db_hint(&target.endpoint.database),
        rendered_sql: String::new(),
        rendered_sql_deterministic: String::new(),
        created_at,
        persisted_to_local_store: false,
    };

    plan.rendered_sql_deterministic = render_migration_sql(
        &plan,
        MigrationRenderOptions {
            include_timestamp: false,
        },
    );
    plan.rendered_sql = render_migration_sql(
        &plan,
        MigrationRenderOptions {
            include_timestamp: true,
        },
    );

    Ok(plan)
}

/// Pure deterministic SQL renderer for `MigrationPlan` (`plan-m5.md §3.4.3`).
/// When `include_timestamp = false`, identical snapshots produce byte-for-byte identical SQL
/// across macOS desktop (UniFFI) and headless `tableray-acceptance`.
#[must_use]
pub fn render_migration_sql(plan: &MigrationPlan, options: MigrationRenderOptions) -> String {
    let mut out = String::new();
    let dialect_name = plan.engine_kind.display_name();

    // Block 1: Header metadata
    out.push_str(
        "-- ============================================================================\n",
    );
    out.push_str("-- TableRay 跨环境结构迁移计划（PlanOnly · 仅导出审阅，未自动执行）\n");
    out.push_str(
        "-- ============================================================================\n",
    );
    out.push_str(&format!("-- 引擎家族: {dialect_name}\n"));
    out.push_str(&format!(
        "-- 期望结构（源端）: {} [{}] | db={} | schema={} | version={} | config_rev={} | snap_rev={}\n",
        plan.desired_display.connection_name,
        plan.desired_display.environment_tag.name,
        plan.desired_endpoint.database,
        plan.desired_endpoint.schema.as_deref().unwrap_or("-"),
        plan.desired_endpoint.server_version,
        plan.desired_endpoint.config_revision,
        plan.desired_snapshot_revision,
    ));
    out.push_str(&format!(
        "-- 准备修改（目标端）: {} [{}] | db={} | schema={} | version={} | config_rev={} | snap_rev={}\n",
        plan.target_display.connection_name,
        plan.target_display.environment_tag.name,
        plan.target_endpoint.database,
        plan.target_endpoint.schema.as_deref().unwrap_or("-"),
        plan.target_endpoint.server_version,
        plan.target_endpoint.config_revision,
        plan.target_snapshot_revision,
    ));
    if options.include_timestamp {
        out.push_str(&format!("-- 生成时间 (UTC): {}\n", plan.created_at));
        out.push_str(&format!("-- 计划编号: {}\n", plan.plan_id));
    }
    out.push_str(&format!(
        "-- 综合风险: {:?} | 迁移步骤数: {} | 前置预检数: {} | 未勾选/未裁决/未覆盖: {}/{}/{}\n",
        plan.overall_risk,
        plan.steps.len(),
        plan.prechecks.len(),
        plan.unselected_items.len(),
        plan.unresolved_renames.len(),
        plan.uncovered_items.len() + plan.permission_gaps.len(),
    ));
    out.push_str(&format!("-- 事务语义提示: {}\n", plan.transaction_notice));
    for warning in &plan.compatibility_warnings {
        out.push_str(&format!("-- [兼容告警] {warning}\n"));
    }
    if let Some(hint) = &plan.target_db_use_hint {
        out.push_str(hint);
        out.push('\n');
    }
    out.push_str(
        "-- ============================================================================\n\n",
    );

    // Block 2: Precheck queries (commented out so the script can be reviewed or run cleanly)
    out.push_str(
        "-- ----------------------------------------------------------------------------\n",
    );
    out.push_str("-- [区块 2] 前置预检查询清单（建议在维护窗口先以只读方式逐条运行确认）\n");
    out.push_str(
        "-- ----------------------------------------------------------------------------\n",
    );
    if plan.prechecks.is_empty() {
        out.push_str("-- (无附加预检查询)\n\n");
    } else {
        for (idx, item) in plan.prechecks.iter().enumerate() {
            out.push_str(&format!(
                "-- [PRECHECK #{:02}] [{:?}] {} | 预期通过条件: {}\n",
                idx + 1,
                item.severity,
                item.title,
                item.expected_condition
            ));
            out.push_str(&format!("--   {}\n", item.sql));
        }
        out.push('\n');
    }

    // Block 3: Ordered DDL statements
    out.push_str(
        "-- ----------------------------------------------------------------------------\n",
    );
    out.push_str("-- [区块 3] 迁移 DDL 语句（按依赖安全拓扑排列，单差异单语句，未自动包裹事务）\n");
    out.push_str(
        "-- ----------------------------------------------------------------------------\n",
    );
    if plan.steps.is_empty() {
        out.push_str("-- (当前未勾选任何可执行的迁移步骤)\n\n");
    } else {
        for step in &plan.steps {
            let non_tx_note = if step.requires_non_tx {
                " [NON-TX / CONCURRENTLY]"
            } else {
                ""
            };
            out.push_str(&format!(
                "-- Step {:02} | [{:?}]{non_tx_note} [{}] {}\n",
                step.step_index + 1,
                step.risk_level,
                step.table_key,
                step.summary
            ));
            if let Some(reason) = &step.risk_reason {
                out.push_str(&format!("--   风险说明: {reason}\n"));
            }
            out.push_str(&format!("{};\n\n", step.sql));
        }
    }

    // Block 4: Unhandled & Uncovered inventory
    out.push_str(
        "-- ----------------------------------------------------------------------------\n",
    );
    out.push_str("-- [区块 4] 未处理项与未覆盖清单\n");
    out.push_str(
        "-- ----------------------------------------------------------------------------\n",
    );
    out.push_str(&format!(
        "-- 4.1 用户未勾选的差异项 ({}):\n",
        plan.unselected_items.len()
    ));
    if plan.unselected_items.is_empty() {
        out.push_str("--   (无)\n");
    } else {
        for item in &plan.unselected_items {
            out.push_str(&format!("--   - {item}\n"));
        }
    }

    out.push_str(&format!(
        "-- 4.2 未裁决的候选改名 ({}):\n",
        plan.unresolved_renames.len()
    ));
    if plan.unresolved_renames.is_empty() {
        out.push_str("--   (无)\n");
    } else {
        for item in &plan.unresolved_renames {
            out.push_str(&format!("--   - {item}\n"));
        }
    }

    out.push_str(&format!(
        "-- 4.3 1.0 未覆盖对象与不支持结构 ({}):\n",
        plan.uncovered_items.len()
    ));
    if plan.uncovered_items.is_empty() {
        out.push_str("--   (无)\n");
    } else {
        for item in &plan.uncovered_items {
            let side = match item.source_side {
                CompareSide::Desired => "源端",
                CompareSide::Target => "目标端",
                CompareSide::Both => "双端",
            };
            let scope = item.table_key.as_deref().unwrap_or("库级");
            out.push_str(&format!(
                "--   - [{side}][{scope}][{}] {}: {}\n",
                item.category, item.name, item.reason
            ));
        }
    }

    out.push_str(&format!(
        "-- 4.4 权限缺口 ({}):\n",
        plan.permission_gaps.len()
    ));
    if plan.permission_gaps.is_empty() {
        out.push_str("--   (无)\n");
    } else {
        for gap in &plan.permission_gaps {
            out.push_str(&format!("--   - [{}] {}\n", gap.scope_label, gap.reason));
        }
    }

    out.push_str("--\n");
    out.push_str("-- 注意：以下对象/差异未包含在本脚本中，执行后两端不保证完全一致。\n");
    out
}

/// Renders standalone executable read-only `prechecks.sql` for directory bundle export.
#[must_use]
pub fn render_prechecks_sql(plan: &MigrationPlan) -> String {
    let mut out = String::new();
    out.push_str("-- TableRay 跨环境结构迁移前置预检查询（只读）\n");
    if let Some(hint) = &plan.target_db_use_hint {
        out.push_str(hint);
        out.push_str("\n\n");
    } else {
        out.push('\n');
    }
    if plan.prechecks.is_empty() {
        out.push_str("-- (当前计划无附加预检查询)\n");
    } else {
        for (idx, item) in plan.prechecks.iter().enumerate() {
            out.push_str(&format!(
                "-- #{:02} [{:?}] {} | 预期通过条件: {}\n{}\n\n",
                idx + 1,
                item.severity,
                item.title,
                item.expected_condition,
                item.sql
            ));
        }
    }
    out
}

/// Renders structured Markdown review summary `report.md` for directory bundle export.
#[must_use]
pub fn render_migration_report_markdown(plan: &MigrationPlan) -> String {
    let mut out = String::new();
    out.push_str("# TableRay 跨环境结构迁移审阅报告（PlanOnly）\n\n");
    out.push_str(&format!(
        "- **期望结构（源端）**：`{}`（{}） · `{}`{}\n",
        plan.desired_display.connection_name,
        plan.desired_display.environment_tag.name,
        plan.desired_endpoint.database,
        plan.desired_endpoint
            .schema
            .as_deref()
            .map(|s| format!(".{s}"))
            .unwrap_or_default()
    ));
    out.push_str(&format!(
        "- **准备修改（目标端）**：`{}`（{}） · `{}`{}\n",
        plan.target_display.connection_name,
        plan.target_display.environment_tag.name,
        plan.target_endpoint.database,
        plan.target_endpoint
            .schema
            .as_deref()
            .map(|s| format!(".{s}"))
            .unwrap_or_default()
    ));
    out.push_str(&format!("- **综合风险**：`{:?}`\n", plan.overall_risk));
    out.push_str(&format!("- **事务语义**：{}\n\n", plan.transaction_notice));

    out.push_str("## 1. 迁移步骤清单\n\n");
    if plan.steps.is_empty() {
        out.push_str("_无选中迁移步骤。_\n\n");
    } else {
        out.push_str("| 序号 | 表 | 风险 | 摘要 |\n|---:|---|---|---|\n");
        for step in &plan.steps {
            out.push_str(&format!(
                "| {} | `{}` | `{:?}` | {} |\n",
                step.step_index + 1,
                step.table_key,
                step.risk_level,
                step.summary
            ));
        }
        out.push('\n');
    }

    out.push_str("## 2. 未处理项与未覆盖清单\n\n");
    out.push_str(&format!(
        "- 未勾选差异项：{}\n- 未裁决候选改名：{}\n- 1.0 未覆盖对象：{}\n- 权限缺口：{}\n\n",
        plan.unselected_items.len(),
        plan.unresolved_renames.len(),
        plan.uncovered_items.len(),
        plan.permission_gaps.len(),
    ));
    out.push_str("> **声明**：以上未处理/未覆盖对象与差异未包含在 `migration.sql` 中，执行后两端不保证完全一致。\n");
    out
}

/// Atomically exports a `MigrationPlan` to a single `.sql` file or a directory bundle
/// using same-directory `0600` temp file + `sync_all()` + atomic `rename` (`plan-m5.md §3.4.3`).
pub fn export_migration_bundle(
    plan: &MigrationPlan,
    output_path: &Path,
    mode: MigrationBundleMode,
) -> Result<MigrationBundleReceipt, EngineError> {
    let mut written_files: Vec<String> = Vec::new();
    let mut total_bytes: u64 = 0;

    match mode {
        MigrationBundleMode::SingleSqlFile => {
            if let Some(parent) = output_path.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent).map_err(|err| {
                    EngineError::new(
                        ErrorCategory::Internal,
                        ExecutionPhase::Execute,
                        KnownEffect::None,
                        false,
                        format!("无法创建导出目录 `{}`：{err}", parent.display()),
                        "请检查目标目录写入权限后重试。",
                    )
                })?;
            }
            let bytes = write_file_atomic_0600(output_path, plan.rendered_sql.as_bytes())?;
            total_bytes += bytes;
            written_files.push(output_path.to_string_lossy().into_owned());
        }
        MigrationBundleMode::PrechecksOnly => {
            if let Some(parent) = output_path.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent).map_err(|err| {
                    EngineError::new(
                        ErrorCategory::Internal,
                        ExecutionPhase::Execute,
                        KnownEffect::None,
                        false,
                        format!("无法创建导出目录 `{}`：{err}", parent.display()),
                        "请检查目标目录写入权限后重试。",
                    )
                })?;
            }
            let prechecks_sql = render_prechecks_sql(plan);
            let bytes = write_file_atomic_0600(output_path, prechecks_sql.as_bytes())?;
            total_bytes += bytes;
            written_files.push(output_path.to_string_lossy().into_owned());
        }
        MigrationBundleMode::DirectoryBundle => {
            fs::create_dir_all(output_path).map_err(|err| {
                EngineError::new(
                    ErrorCategory::Internal,
                    ExecutionPhase::Execute,
                    KnownEffect::None,
                    false,
                    format!("无法创建迁移包目录 `{}`：{err}", output_path.display()),
                    "请检查目录权限后重试。",
                )
            })?;
            let files: [(&str, String); 3] = [
                ("migration.sql", plan.rendered_sql.clone()),
                ("prechecks.sql", render_prechecks_sql(plan)),
                ("report.md", render_migration_report_markdown(plan)),
            ];
            // Stage all 3 temp files first (`0600` + `sync_all`) before renaming any target (`E-15`).
            let mut staged: Vec<(std::path::PathBuf, std::path::PathBuf, u64)> =
                Vec::with_capacity(files.len());
            for (name, content) in files {
                let target = output_path.join(name);
                match stage_temp_file_0600(&target, content.as_bytes()) {
                    Ok((tmp, bytes)) => staged.push((tmp, target, bytes)),
                    Err(err) => {
                        for (old_tmp, _, _) in staged {
                            let _ = fs::remove_file(old_tmp);
                        }
                        return Err(err);
                    }
                }
            }
            for (idx, (tmp, target, bytes)) in staged.iter().enumerate() {
                if let Err(err) = fs::rename(tmp, target) {
                    for (rem_tmp, _, _) in &staged[idx..] {
                        let _ = fs::remove_file(rem_tmp);
                    }
                    return Err(EngineError::new(
                        ErrorCategory::Internal,
                        ExecutionPhase::Execute,
                        KnownEffect::None,
                        false,
                        format!("原子替换目标文件 `{}` 失败：{err}", target.display()),
                        "请检查目标文件是否被锁定或只读。",
                    ));
                }
                total_bytes += *bytes;
                written_files.push(target.to_string_lossy().into_owned());
            }
        }
    }

    Ok(MigrationBundleReceipt {
        plan_id: plan.plan_id.clone(),
        bundle_mode: mode,
        output_path: output_path.to_string_lossy().into_owned(),
        written_files,
        total_bytes,
    })
}

fn stage_temp_file_0600(
    target: &Path,
    content: &[u8],
) -> Result<(std::path::PathBuf, u64), EngineError> {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("migration.sql");
    let tmp_path = parent.join(format!(".{file_name}.{}.tmp", ulid::Ulid::new()));

    let write_result = (|| -> std::io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp_path)?;
        file.write_all(content)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Execute,
            KnownEffect::None,
            false,
            format!("原子写入迁移文件 `{}` 失败：{err}", target.display()),
            "请检查磁盘空间与目标路径权限后重试，已有文件未被损毁。",
        ));
    }

    Ok((tmp_path, content.len() as u64))
}

fn write_file_atomic_0600(target: &Path, content: &[u8]) -> Result<u64, EngineError> {
    let (tmp_path, len) = stage_temp_file_0600(target, content)?;
    if let Err(err) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Execute,
            KnownEffect::None,
            false,
            format!("原子替换目标文件 `{}` 失败：{err}", target.display()),
            "请检查目标文件是否被锁定或只读。",
        ));
    }

    Ok(len)
}

fn phase_for_action(action: &SchemaDiffAction) -> MigrationStepPhase {
    match action {
        SchemaDiffAction::CreateTable { .. } => MigrationStepPhase::CreateTable,
        SchemaDiffAction::DropIndex { .. } => MigrationStepPhase::DropIndex,
        SchemaDiffAction::RenameColumn { .. } => MigrationStepPhase::RenameColumn,
        SchemaDiffAction::AddColumn { .. } => MigrationStepPhase::AddColumn,
        SchemaDiffAction::AlterColumn { .. } => MigrationStepPhase::AlterColumn,
        SchemaDiffAction::AlterTableMeta { .. } => MigrationStepPhase::AlterTableMeta,
        SchemaDiffAction::AddIndex { .. } | SchemaDiffAction::ModifyIndex { .. } => {
            MigrationStepPhase::AddIndex
        }
        SchemaDiffAction::DropColumn { .. } => MigrationStepPhase::DropColumn,
        SchemaDiffAction::DropTable { .. } => MigrationStepPhase::DropTable,
    }
}

fn action_tiebreak_key(item: &SchemaDiffItem) -> (u32, &str) {
    match &item.action {
        SchemaDiffAction::AddColumn { desired_column, .. } => {
            (desired_column.ordinal, item.object_name.as_str())
        }
        _ => (0, item.object_name.as_str()),
    }
}

fn current_utc_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::{
        ColumnDefaultKind, ColumnSchemaSpec, CompareEndpointDisplay, CompareEndpointIdentity,
        ConnectionId, DATABASE_SCHEMA_SNAPSHOT_V1, DialectColumnMeta, DialectIndexMeta,
        DialectNormalizer, DialectSqlEmitter, DialectSyntax, DialectTableMeta, EmittedMigrationSql,
        EngineKind, EnvironmentTag, IndexKeyPart, IndexKind, IndexSchemaSpec, IndexSortDirection,
        MigrationAllowedAction, NormalizedColumnMeta, NormalizedColumnSpec, NormalizedDefaultKind,
        NormalizedIndexKeyPart, NormalizedIndexMeta, NormalizedIndexSpec, NormalizedTableMeta,
        NormalizedTableSpec, NormalizedTypeFamily, ObjectIdentity, ObjectType, PlanBindingMode,
        PrecheckItem, PrecheckSeverity, ProfileDraft, SafetyProfile, SnapshotScopeKind,
        SqlLexerProfile, SshPolicy, TableSchemaSnapshot, TlsPolicy, TypedValue, quote_mysql_ident,
    };

    struct StubSyntax;
    impl DialectSyntax for StubSyntax {
        fn engine_kind(&self) -> EngineKind {
            EngineKind::MySql
        }
        fn default_port(&self) -> u16 {
            3306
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
            quote_mysql_ident(ident)
        }
        fn qualify_object(&self, target: &ObjectIdentity) -> String {
            format!(
                "{}.{}",
                quote_mysql_ident(&target.database),
                quote_mysql_ident(&target.object_name)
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
            format!("INSERT INTO {qualified_table} () VALUES ();")
        }
        fn empty_table_meta_fallback(&self) -> DialectTableMeta {
            DialectTableMeta::MySql {
                engine: None,
                charset: None,
                collation: None,
                row_format: None,
                auto_increment: None,
                is_partitioned: false,
            }
        }
        fn lexer_profile(&self) -> SqlLexerProfile {
            SqlLexerProfile::mysql_default()
        }
        fn format_preview_literal(&self, _value: &TypedValue) -> String {
            "NULL".to_owned()
        }
        fn migration_target_db_hint(&self, database: &str) -> Option<String> {
            Some(format!(
                "-- 建议先确认目标库：USE {};",
                quote_mysql_ident(database)
            ))
        }
        fn sample_preview_create_table_sql(&self) -> &'static str {
            "CREATE TABLE `orders` (`id` bigint);"
        }
    }

    struct StubNormalizer;
    impl DialectNormalizer for StubNormalizer {
        fn engine_kind(&self) -> EngineKind {
            EngineKind::MySql
        }
        fn normalize_table(&self, snapshot: &TableSchemaSnapshot) -> NormalizedTableSpec {
            NormalizedTableSpec {
                schema: snapshot.identity.schema.clone(),
                table_name: snapshot.identity.object_name.clone(),
                comment: snapshot.comment.clone(),
                columns: snapshot
                    .columns
                    .iter()
                    .map(|c| NormalizedColumnSpec {
                        ordinal: c.ordinal,
                        name: c.name.clone(),
                        canonical_type: c.data_type.to_ascii_lowercase(),
                        raw_type: c.data_type.clone(),
                        type_family: if c.data_type.starts_with("varchar") {
                            NormalizedTypeFamily::String
                        } else {
                            NormalizedTypeFamily::Integer
                        },
                        char_max_length: None,
                        nullable: c.nullable,
                        default_value: NormalizedDefaultKind::None,
                        is_primary_key: c.is_primary_key,
                        is_generated: false,
                        comment: c.comment.clone(),
                        dialect_meta: NormalizedColumnMeta::MySql {
                            charset: None,
                            collation: None,
                            auto_increment: false,
                            on_update_expression: None,
                            generation_expression: None,
                            generation_kind: None,
                        },
                    })
                    .collect(),
                indexes: snapshot
                    .indexes
                    .iter()
                    .map(|i| NormalizedIndexSpec {
                        name: i.name.clone(),
                        kind: i.kind,
                        method: i.method.to_ascii_lowercase(),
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
                        include_columns: vec![],
                        comment: None,
                        dialect_meta: NormalizedIndexMeta::MySql { is_visible: true },
                        is_supported_for_migration: true,
                        unsupported_reason: None,
                    })
                    .collect(),
                primary_key_columns: vec!["id".to_owned()],
                foreign_keys: vec![],
                check_constraints: vec![],
                triggers: vec![],
                table_meta: NormalizedTableMeta::MySql {
                    engine: Some("innodb".to_owned()),
                    charset: Some("utf8mb4".to_owned()),
                    collation: Some("utf8mb4_0900_ai_ci".to_owned()),
                    row_format: None,
                    is_partitioned: false,
                },
                uncovered_items: vec![],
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

    struct StubEmitter;
    impl DialectSqlEmitter for StubEmitter {
        fn engine_kind(&self) -> EngineKind {
            EngineKind::MySql
        }
        fn emit_step_sql(
            &self,
            _ep: &CompareEndpointIdentity,
            _schema: Option<&str>,
            item: &SchemaDiffItem,
            _conc: bool,
        ) -> Result<Vec<EmittedMigrationSql>, EngineError> {
            let sql = match &item.action {
                SchemaDiffAction::AddColumn { desired_column, .. } => format!(
                    "ALTER TABLE `{}` ADD COLUMN `{}` {}",
                    item.table_name, desired_column.name, desired_column.data_type
                ),
                SchemaDiffAction::RenameColumn {
                    old_name, new_name, ..
                } => format!(
                    "ALTER TABLE `{}` RENAME COLUMN `{old_name}` TO `{new_name}`",
                    item.table_name
                ),
                SchemaDiffAction::DropColumn { target_column, .. } => format!(
                    "ALTER TABLE `{}` DROP COLUMN `{}`",
                    item.table_name, target_column.name
                ),
                SchemaDiffAction::ModifyIndex { desired_index, .. } => format!(
                    "ALTER TABLE `{}` DROP INDEX `{}`, ADD INDEX `{}`",
                    item.table_name, desired_index.name, desired_index.name
                ),
                _ => format!("-- {}", item.summary),
            };
            Ok(vec![EmittedMigrationSql {
                sql,
                summary: item.summary.clone(),
                requires_non_tx: false,
                risk_reason_extra: None,
                phase_override: None,
            }])
        }
        fn emit_prechecks(
            &self,
            _ep: &CompareEndpointIdentity,
            _schema: Option<&str>,
            item: &SchemaDiffItem,
        ) -> Vec<PrecheckItem> {
            vec![PrecheckItem {
                id: format!("pc::{}", item.diff_item_id),
                title: format!("Precheck {}", item.object_name),
                target_table: item.table_name.clone(),
                severity: PrecheckSeverity::Info,
                sql: "SELECT 1;".to_owned(),
                expected_condition: "ok".to_owned(),
            }]
        }
        fn transaction_notice(&self, _has_non_tx_steps: bool) -> String {
            "MySQL DDL implicit commit".to_owned()
        }
    }

    fn mk_col(ordinal: u32, name: &str, ty: &str) -> ColumnSchemaSpec {
        ColumnSchemaSpec {
            ordinal,
            name: name.to_owned(),
            data_type: ty.to_owned(),
            nullable: true,
            default_value: ColumnDefaultKind::None,
            is_primary_key: name == "id",
            comment: None,
            dialect_meta: DialectColumnMeta::MySql {
                charset: None,
                collation: None,
                auto_increment: false,
                on_update_expression: None,
                generation_expression: None,
                generation_kind: None,
                extra_raw: String::new(),
            },
        }
    }

    fn mk_snap(
        conn_id: &str,
        config_rev: u64,
        safety: SafetyProfile,
        cols: Vec<ColumnSchemaSpec>,
        idx_col: &str,
    ) -> DatabaseSchemaSnapshot {
        let tbl = TableSchemaSnapshot {
            identity: ObjectIdentity {
                connection_id: ConnectionId(conn_id.to_owned()),
                config_revision: config_rev,
                account_context: "dev".to_owned(),
                database: "sales".to_owned(),
                schema: None,
                object_type: ObjectType::Table,
                object_name: "orders".to_owned(),
            },
            engine_kind: EngineKind::MySql,
            server_version: "8.4.4".to_owned(),
            snapshot_revision: 1,
            schema_digest: "d".to_owned(),
            captured_at: "2027-01-01T00:00:00Z".to_owned(),
            comment: None,
            columns: cols,
            indexes: vec![IndexSchemaSpec {
                name: "idx_note".to_owned(),
                kind: IndexKind::Regular,
                method: "BTREE".to_owned(),
                key_parts: vec![IndexKeyPart {
                    ordinal: 0,
                    column_name: Some(idx_col.to_owned()),
                    expression: None,
                    direction: IndexSortDirection::Asc,
                    prefix_length: None,
                    nulls_order: None,
                }],
                include_columns: vec![],
                comment: None,
                dialect_meta: DialectIndexMeta::MySql { is_visible: true },
            }],
            foreign_keys: vec![],
            check_constraints: vec![],
            triggers: vec![],
            table_meta: DialectTableMeta::MySql {
                engine: Some("InnoDB".to_owned()),
                charset: Some("utf8mb4".to_owned()),
                collation: Some("utf8mb4_0900_ai_ci".to_owned()),
                row_format: None,
                auto_increment: None,
                is_partitioned: false,
            },
            raw_ddl: String::new(),
            uncovered_items: vec![],
        };
        DatabaseSchemaSnapshot {
            schema_v: DATABASE_SCHEMA_SNAPSHOT_V1,
            snapshot_id: format!("snap_{conn_id}"),
            endpoint: CompareEndpointIdentity {
                connection_id: ConnectionId(conn_id.to_owned()),
                config_revision: config_rev,
                account_context: "dev".to_owned(),
                engine_kind: EngineKind::MySql,
                server_version: "8.4.4".to_owned(),
                database: "sales".to_owned(),
                schema: None,
            },
            display: CompareEndpointDisplay {
                connection_name: conn_id.to_owned(),
                environment_tag: EnvironmentTag::dev(),
                safety_profile: safety,
            },
            scope: SnapshotScopeKind::WholeDatabase,
            snapshot_revision: 1,
            schema_digest: "db_digest".to_owned(),
            captured_at: "2027-01-01T00:00:00Z".to_owned(),
            tables: vec![tbl],
            uncovered_items: vec![],
            permission_gaps: vec![],
        }
    }

    #[test]
    fn migration_plan_orders_phases_suppresses_redundant_index_and_exports_atomically() {
        let desired = mk_snap(
            "conn_dev",
            1,
            SafetyProfile::Standard,
            vec![
                mk_col(0, "id", "bigint"),
                mk_col(1, "order_note", "varchar(64)"),
                mk_col(2, "remark", "varchar(255)"),
            ],
            "order_note",
        );
        let target = mk_snap(
            "conn_test",
            1,
            SafetyProfile::Standard,
            vec![
                mk_col(0, "id", "bigint"),
                mk_col(1, "note", "varchar(64)"),
                mk_col(2, "legacy_code", "bigint"),
            ],
            "note",
        );

        let mut decisions = BTreeMap::new();
        decisions.insert(
            "rc::orders::note->order_note".to_owned(),
            RenameDecision::RenameColumn,
        );
        let req = MigrationPlanRequest {
            binding_mode: PlanBindingMode::OfflineSnapshots,
            selected_item_ids: vec![
                "tbl::orders::add_col::remark".to_owned(),
                "rc::orders::note->order_note".to_owned(),
                "tbl::orders::mod_idx::idx_note".to_owned(),
            ],
            rename_decisions: decisions,
            filter_metadata_only: false,
            pg_index_concurrently: false,
        };

        let plan = prepare_migration_plan(
            &desired,
            &target,
            &StubNormalizer,
            &StubEmitter,
            &StubSyntax,
            &req,
        )
        .unwrap();
        assert_eq!(plan.allowed_action, MigrationAllowedAction::ExportOnly);
        // Redundant `idx_note` rebuild MUST be suppressed after confirmed rename `note -> order_note`!
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(plan.steps[0].phase, MigrationStepPhase::RenameColumn);
        assert_eq!(plan.steps[1].phase, MigrationStepPhase::AddColumn);
        assert!(
            plan.unselected_items
                .iter()
                .any(|u| u.contains("legacy_code"))
        );
        assert!(
            plan.rendered_sql_deterministic
                .contains("RENAME COLUMN `note` TO `order_note`")
        );
        assert!(plan.rendered_sql_deterministic.contains("legacy_code"));
        assert!(
            plan.rendered_sql_deterministic
                .contains("以下对象/差异未包含在本脚本中，执行后两端不保证完全一致")
        );

        // Atomic export: single file & directory bundle
        let tmp = tempfile::tempdir().unwrap();
        let single_path = tmp.path().join("mig.sql");
        let r1 = export_migration_bundle(&plan, &single_path, MigrationBundleMode::SingleSqlFile)
            .unwrap();
        assert_eq!(r1.written_files.len(), 1);
        assert!(single_path.is_file());

        let bundle_dir = tmp.path().join("bundle");
        let r2 = export_migration_bundle(&plan, &bundle_dir, MigrationBundleMode::DirectoryBundle)
            .unwrap();
        assert_eq!(r2.written_files.len(), 3);
        assert!(bundle_dir.join("migration.sql").is_file());
        assert!(bundle_dir.join("prechecks.sql").is_file());
        assert!(bundle_dir.join("report.md").is_file());
    }

    #[test]
    fn protected_and_readonly_endpoints_never_persist_plans_and_online_mode_checks_revision() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = crate::CoreEngineFacade::initialize_with_spi_adapters(
            crate::CoreEngineConfig::with_data_dir(tmp.path()),
            vec![],
            vec![std::sync::Arc::new(StubSyntax)],
            vec![],
            vec![std::sync::Arc::new(StubNormalizer)],
            vec![std::sync::Arc::new(StubEmitter)],
            vec![],
        )
        .unwrap();

        let dev_prof = engine
            .save_profile(ProfileDraft {
                connection_id: None,
                name: "dev".to_owned(),
                group_name: "g".to_owned(),
                environment_tag: EnvironmentTag::dev(),
                safety_profile: SafetyProfile::Standard,
                engine_kind: EngineKind::MySql,
                endpoint: tableray_domain::ConnectionEndpoint::Tcp {
                    host: "127.0.0.1".to_owned(),
                    port: 3306,
                    username: "dev".to_owned(),
                    tls_policy: TlsPolicy::Disabled,
                    ssh_policy: SshPolicy::None,
                    credential_ref: None,
                },
                default_database: Some("sales".to_owned()),
                timezone_policy: None,
            })
            .unwrap()
            .profile;

        let prod_prof = engine
            .save_profile(ProfileDraft {
                connection_id: None,
                name: "prod".to_owned(),
                group_name: "g".to_owned(),
                environment_tag: EnvironmentTag::prod(),
                safety_profile: SafetyProfile::Protected,
                engine_kind: EngineKind::MySql,
                endpoint: tableray_domain::ConnectionEndpoint::Tcp {
                    host: "127.0.0.1".to_owned(),
                    port: 3307,
                    username: "prod".to_owned(),
                    tls_policy: TlsPolicy::Disabled,
                    ssh_policy: SshPolicy::None,
                    credential_ref: None,
                },
                default_database: Some("sales".to_owned()),
                timezone_policy: None,
            })
            .unwrap()
            .profile;

        let desired = mk_snap(
            &dev_prof.connection_id.0,
            dev_prof.config_revision,
            SafetyProfile::Standard,
            vec![
                mk_col(0, "id", "bigint"),
                mk_col(1, "remark", "varchar(64)"),
            ],
            "id",
        );
        let target_prod = mk_snap(
            &prod_prof.connection_id.0,
            prod_prof.config_revision,
            SafetyProfile::Protected,
            vec![mk_col(0, "id", "bigint")],
            "id",
        );

        let req = MigrationPlanRequest {
            binding_mode: PlanBindingMode::OnlineProfiles,
            selected_item_ids: vec!["tbl::orders::add_col::remark".to_owned()],
            rename_decisions: BTreeMap::new(),
            filter_metadata_only: false,
            pg_index_concurrently: false,
        };

        // 1. Target is Protected -> plan succeeds in memory, MUST NOT persist to SQLite!
        let plan_prod = engine
            .prepare_migration_plan(&desired, &target_prod, &req)
            .unwrap();
        assert!(!plan_prod.persisted_to_local_store);
        assert_eq!(engine.store().count_m5_compare_records().unwrap(), (0, 0));

        // 2. Stale config_revision in OnlineProfiles mode -> rejected with Conflict!
        let mut stale_target = target_prod.clone();
        stale_target.endpoint.config_revision += 99;
        let err = engine
            .prepare_migration_plan(&desired, &stale_target, &req)
            .expect_err("stale revision must fail");
        assert_eq!(err.category, ErrorCategory::Conflict);

        // 3. Both Standard -> persists cleanly to change_plans(plan_kind='migration')
        let target_std = mk_snap(
            &dev_prof.connection_id.0,
            dev_prof.config_revision,
            SafetyProfile::Standard,
            vec![mk_col(0, "id", "bigint")],
            "id",
        );
        let plan_std = engine
            .prepare_migration_plan(&desired, &target_std, &req)
            .unwrap();
        assert!(plan_std.persisted_to_local_store);
        assert_eq!(engine.store().count_m5_compare_records().unwrap(), (0, 1));
        assert!(
            engine
                .load_migration_plan(&plan_std.plan_id)
                .unwrap()
                .is_some()
        );
    }
}
