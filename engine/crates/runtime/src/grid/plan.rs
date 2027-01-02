use std::collections::{HashMap, HashSet};

use tableray_domain::{
    CapabilityMatrix, ColumnEditInfo, ColumnEditMode, ConnectionProfile, DialectSyntax,
    EditDraftSubmission, EngineError, ErrorCategory, ExecutionPhase, KnownEffect,
    MAX_ROWS_PER_COMMIT_BATCH, RowChangePlan, RowPlanStep, SafetyProfile, TableEditCapability,
    TypedValue, compare_row_identity,
};

use crate::storage::{LocalStore, utc_rfc3339_now};
use crate::task::verification::check_prepare_gates;

/// Lock-free preparation and persistence of an immutable `RowChangePlan` (`blueprint.md §6.1`).
pub fn prepare_row_changes_inner(
    store: &LocalStore,
    syntax: &dyn DialectSyntax,
    profile: &ConnectionProfile,
    capability: &TableEditCapability,
    cached_capabilities: Option<&CapabilityMatrix>,
    submission: EditDraftSubmission,
) -> Result<RowChangePlan, EngineError> {
    build_row_change_plan_inner(
        store,
        syntax,
        profile,
        capability,
        cached_capabilities,
        submission,
        true,
    )
}

/// Stateless, lock-free SQL and diff preview without persisting a row into `change_plans`.
pub fn preview_row_changes_inner(
    store: &LocalStore,
    syntax: &dyn DialectSyntax,
    profile: &ConnectionProfile,
    capability: &TableEditCapability,
    cached_capabilities: Option<&CapabilityMatrix>,
    submission: EditDraftSubmission,
) -> Result<RowChangePlan, EngineError> {
    build_row_change_plan_inner(
        store,
        syntax,
        profile,
        capability,
        cached_capabilities,
        submission,
        false,
    )
}

fn build_row_change_plan_inner(
    store: &LocalStore,
    syntax: &dyn DialectSyntax,
    profile: &ConnectionProfile,
    capability: &TableEditCapability,
    cached_capabilities: Option<&CapabilityMatrix>,
    submission: EditDraftSubmission,
    persist: bool,
) -> Result<RowChangePlan, EngineError> {
    // 1. Identity & config_revision consistency check.
    if profile.connection_id != submission.target.connection_id
        || profile.config_revision != submission.target.config_revision
    {
        return Err(EngineError::new(
            ErrorCategory::Conflict,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "连接配置已发生修订变更（草稿修订 v{}，当前连接修订 v{}），旧草稿计划已失效。",
                submission.target.config_revision, profile.config_revision
            ),
            "请刷新表数据后重新审查再提交。",
        ));
    }

    // 2. SafetyProfile ReadOnlyGuard & SupportTier hard block.
    if profile.safety_profile == SafetyProfile::ReadOnlyGuard {
        return Err(EngineError::new(
            ErrorCategory::Permission,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "当前连接处于 ReadOnlyGuard 只读护栏，禁止生成或执行写入计划。",
            "如需写入，请调整连接安全护栏档位或切换至可写连接。",
        ));
    }
    if let Some(caps) = cached_capabilities
        && !caps.row_edit.is_writable()
    {
        return Err(EngineError::new(
            ErrorCategory::Permission,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "当前服务端 {}（{:?}）不支持图形行编辑（row_edit = {:?}）。",
                caps.server_version, caps.support_tier, caps.row_edit
            ),
            "如需排查或应急操作，请在 SQL 编辑器中手动编写并审阅 SQL。",
        ));
    }

    // 3. ADR-0002 VerificationItem gate check (Object hard block + list open Database items).
    let unacknowledged_db_verifications = check_prepare_gates(store, &submission.target)?;

    // 4. Table editability & schema_digest drift check.
    if !capability.editable {
        return Err(EngineError::new(
            ErrorCategory::Permission,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            capability
                .read_only_reason
                .clone()
                .unwrap_or_else(|| "当前表不允许图形编辑。".to_owned()),
            "请确认表具备完整主键、为受支持存储引擎且当前账号具有写权限。",
        ));
    }

    if !submission.base_schema_digest.is_empty()
        && submission.base_schema_digest != capability.schema_digest
    {
        return Err(EngineError::new(
            ErrorCategory::Conflict,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "目标表结构已发生变更（schema_digest 不匹配），当前暂存草稿无法直接生成计划。",
            "请刷新表结构与数据后重新核对修改。",
        ));
    }

    // 5. Row count bounds (1..=200).
    let total_rows = submission.inserts.len() + submission.updates.len() + submission.deletes.len();
    if total_rows == 0 {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "当前没有待提交的行变更。",
            "请先在网格中新增、修改或标记删除记录。",
        ));
    }
    if total_rows > MAX_ROWS_PER_COMMIT_BATCH {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "单批图形提交上限为 {MAX_ROWS_PER_COMMIT_BATCH} 行（当前共 {total_rows} 行）。"
            ),
            "请分批提交，每批将在独立短事务中核验执行。",
        ));
    }

    let col_map: HashMap<&str, &ColumnEditInfo> = capability
        .columns
        .iter()
        .map(|c| (c.meta.name.as_str(), c))
        .collect();
    let pk_set: HashSet<&str> = capability
        .primary_key_columns
        .iter()
        .map(String::as_str)
        .collect();

    // 6. Validate updates, deletes, inserts thoroughly.
    let mut updates = submission.updates;
    let mut deletes = submission.deletes;
    let inserts = submission.inserts;

    let mut changed_cell_count: u32 = 0;

    for upd in &updates {
        validate_row_pk(&upd.row_identity.pk_values, &capability.primary_key_columns)?;
        if upd.changed_cells.is_empty() {
            return Err(EngineError::new(
                ErrorCategory::Constraint,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "存在未包含任何修改列的更新行草稿。",
                "请撤销空变更行后再生成计划。",
            ));
        }
        for cell in &upd.changed_cells {
            let Some(col_info) = col_map.get(cell.column_name.as_str()) else {
                return Err(EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("修改目标列 `{}` 不存在于当前表结构中。", cell.column_name),
                    "请刷新表结构后重试。",
                ));
            };
            if pk_set.contains(cell.column_name.as_str()) {
                return Err(EngineError::new(
                    ErrorCategory::Constraint,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("1.0 禁止在已有行上原位修改主键列 `{}`。", cell.column_name),
                    "如需修改主键，请在 SQL 标签中手动审查执行。",
                ));
            }
            if col_info.is_generated {
                return Err(EngineError::new(
                    ErrorCategory::Constraint,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("生成列 `{}` 为只读列，不可写入。", cell.column_name),
                    "请撤销对生成列的修改。",
                ));
            }
            validate_cell_value_for_column(col_info, &cell.value, false)?;
            changed_cell_count = changed_cell_count.saturating_add(1);
        }
    }

    for del in &deletes {
        validate_row_pk(&del.row_identity.pk_values, &capability.primary_key_columns)?;
    }

    for ins in &inserts {
        for cell in &ins.cells {
            let Some(col_info) = col_map.get(cell.column_name.as_str()) else {
                return Err(EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("新增行列 `{}` 不存在于当前表结构中。", cell.column_name),
                    "请刷新表结构后重试。",
                ));
            };
            if col_info.is_generated && !matches!(cell.value, TypedValue::DbDefault) {
                return Err(EngineError::new(
                    ErrorCategory::Constraint,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("生成列 `{}` 不可显式赋值。", cell.column_name),
                    "请保留该列为数据库默认值。",
                ));
            }
            validate_cell_value_for_column(col_info, &cell.value, true)?;
            changed_cell_count = changed_cell_count.saturating_add(1);
        }
    }

    // 7. Sort updates & deletes ascending by primary key to prevent cross-transaction deadlocks.
    updates.sort_by(|a, b| compare_row_identity(&a.row_identity, &b.row_identity));
    deletes.sort_by(|a, b| compare_row_identity(&a.row_identity, &b.row_identity));

    let insert_count = inserts.len() as u32;
    let update_count = updates.len() as u32;
    let delete_count = deletes.len() as u32;

    let mut steps = Vec::with_capacity(total_rows);
    let mut preview_sql = Vec::with_capacity(total_rows);
    let mut readable_preview_sql = Vec::with_capacity(total_rows);

    for upd in updates {
        preview_sql.push(format_preview_update(syntax, &submission.target, &upd));
        readable_preview_sql.push(format_readable_update(syntax, &submission.target, &upd));
        steps.push(RowPlanStep::Update(upd));
    }
    for del in deletes {
        preview_sql.push(format_preview_delete(syntax, &submission.target, &del));
        readable_preview_sql.push(format_readable_delete(syntax, &submission.target, &del));
        steps.push(RowPlanStep::Delete(del));
    }
    for ins in inserts {
        preview_sql.push(format_preview_insert(syntax, &submission.target, &ins));
        readable_preview_sql.push(format_readable_insert(syntax, &submission.target, &ins));
        steps.push(RowPlanStep::Insert(ins));
    }

    let plan = RowChangePlan {
        plan_id: if persist {
            format!("plan_{}", ulid::Ulid::new())
        } else {
            "preview_only".to_owned()
        },
        target: submission.target.clone(),
        base_schema_digest: capability.schema_digest.clone(),
        steps,
        insert_count,
        update_count,
        delete_count,
        changed_cell_count,
        preview_sql,
        readable_preview_sql,
        requires_protected_confirmation: profile.safety_profile == SafetyProfile::Protected,
        protected_target_label: submission.target.database.clone(),
        unacknowledged_db_verifications,
        created_at: utc_rfc3339_now(),
    };

    if persist {
        store.save_row_change_plan(&plan)?;
    }
    Ok(plan)
}

fn validate_row_pk(
    pk_values: &[tableray_domain::NamedTypedValue],
    expected_pk_columns: &[String],
) -> Result<(), EngineError> {
    if pk_values.len() != expected_pk_columns.len() {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "行主键标识不完整，无法安全定位记录。",
            "请刷新表数据后重试。",
        ));
    }
    for (pk, expected_name) in pk_values.iter().zip(expected_pk_columns.iter()) {
        if pk.column_name != *expected_name {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!(
                    "主键列顺序不匹配（期望 `{expected_name}`，实际 `{}`）。",
                    pk.column_name
                ),
                "请刷新表数据后重试。",
            ));
        }
        if matches!(
            pk.value,
            TypedValue::Null | TypedValue::Unloaded { .. } | TypedValue::DbDefault
        ) {
            return Err(EngineError::new(
                ErrorCategory::Constraint,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("主键值 `{expected_name}` 不可为空或未加载态。"),
                "请刷新表数据后重试。",
            ));
        }
    }
    Ok(())
}

fn validate_cell_value_for_column(
    col_info: &ColumnEditInfo,
    value: &TypedValue,
    is_insert: bool,
) -> Result<(), EngineError> {
    if matches!(value, TypedValue::Unloaded { .. }) {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "列 `{}` 仍为未加载预览态（Unloaded），禁止以截断预览覆盖真实数据。",
                col_info.meta.name
            ),
            "请先加载完整原始值后再编辑提交。",
        ));
    }
    if matches!(value, TypedValue::DbDefault) && !is_insert {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("DbDefault 仅可用于新增行（列 `{}`）。", col_info.meta.name),
            "请为已有行指定明确值或 NULL。",
        ));
    }
    if matches!(value, TypedValue::Null) && !col_info.meta.nullable {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("非空列 `{}` 不允许写入 NULL。", col_info.meta.name),
            "请输入有效值或撤销修改。",
        ));
    }

    match &col_info.edit_mode {
        ColumnEditMode::Editable => Ok(()),
        ColumnEditMode::NullOnlyWhenNullable { reason } => {
            if matches!(value, TypedValue::Null | TypedValue::DbDefault) {
                Ok(())
            } else {
                Err(EngineError::new(
                    ErrorCategory::Constraint,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("列 `{}`：{reason}", col_info.meta.name),
                    "1.0 二进制/几何/自定义列仅支持显式置为 NULL。",
                ))
            }
        }
        ColumnEditMode::ReadOnly { reason } => {
            if is_insert
                && ((col_info.is_primary_key && !col_info.is_generated)
                    || matches!(value, TypedValue::DbDefault))
            {
                Ok(())
            } else {
                Err(EngineError::new(
                    ErrorCategory::Constraint,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("只读列 `{}` 禁止写入：{reason}", col_info.meta.name),
                    "请撤销该列修改。",
                ))
            }
        }
    }
}

fn format_preview_update(
    syntax: &dyn DialectSyntax,
    target: &tableray_domain::ObjectIdentity,
    upd: &tableray_domain::RowUpdateDraft,
) -> String {
    let mut param_idx = 1_usize;
    let sets: Vec<String> = upd
        .changed_cells
        .iter()
        .map(|c| {
            let col = syntax.quote_identifier(&c.column_name);
            if matches!(c.value, TypedValue::Null) {
                format!("{col} = NULL")
            } else {
                let p = syntax.bind_placeholder(param_idx);
                param_idx += 1;
                format!("{col} = {p}")
            }
        })
        .collect();
    let wheres: Vec<String> = upd
        .row_identity
        .pk_values
        .iter()
        .map(|pk| {
            let col = syntax.quote_identifier(&pk.column_name);
            let p = syntax.bind_placeholder(param_idx);
            param_idx += 1;
            format!("{col} = {p}")
        })
        .collect();
    format!(
        "UPDATE {} SET {} WHERE {};",
        syntax.qualify_object(target),
        sets.join(", "),
        wheres.join(" AND ")
    )
}

fn format_readable_update(
    syntax: &dyn DialectSyntax,
    target: &tableray_domain::ObjectIdentity,
    upd: &tableray_domain::RowUpdateDraft,
) -> String {
    let sets: Vec<String> = upd
        .changed_cells
        .iter()
        .map(|c| {
            format!(
                "{} = {}",
                syntax.quote_identifier(&c.column_name),
                syntax.format_preview_literal(&c.value)
            )
        })
        .collect();
    let wheres: Vec<String> = upd
        .row_identity
        .pk_values
        .iter()
        .map(|pk| {
            format!(
                "{} = {}",
                syntax.quote_identifier(&pk.column_name),
                syntax.format_preview_literal(&pk.value)
            )
        })
        .collect();
    format!(
        "UPDATE {} SET {} WHERE {};",
        syntax.qualify_object(target),
        sets.join(", "),
        wheres.join(" AND ")
    )
}

fn format_preview_delete(
    syntax: &dyn DialectSyntax,
    target: &tableray_domain::ObjectIdentity,
    del: &tableray_domain::RowDeleteDraft,
) -> String {
    let wheres: Vec<String> = del
        .row_identity
        .pk_values
        .iter()
        .enumerate()
        .map(|(i, pk)| {
            let col = syntax.quote_identifier(&pk.column_name);
            let p = syntax.bind_placeholder(i + 1);
            format!("{col} = {p}")
        })
        .collect();
    format!(
        "DELETE FROM {} WHERE {};",
        syntax.qualify_object(target),
        wheres.join(" AND ")
    )
}

fn format_readable_delete(
    syntax: &dyn DialectSyntax,
    target: &tableray_domain::ObjectIdentity,
    del: &tableray_domain::RowDeleteDraft,
) -> String {
    let wheres: Vec<String> = del
        .row_identity
        .pk_values
        .iter()
        .map(|pk| {
            format!(
                "{} = {}",
                syntax.quote_identifier(&pk.column_name),
                syntax.format_preview_literal(&pk.value)
            )
        })
        .collect();
    format!(
        "DELETE FROM {} WHERE {};",
        syntax.qualify_object(target),
        wheres.join(" AND ")
    )
}

fn format_preview_insert(
    syntax: &dyn DialectSyntax,
    target: &tableray_domain::ObjectIdentity,
    ins: &tableray_domain::RowInsertDraft,
) -> String {
    let mut cols = Vec::new();
    let mut vals = Vec::new();
    let mut param_idx = 1_usize;
    for c in &ins.cells {
        if matches!(c.value, TypedValue::DbDefault) {
            continue;
        }
        cols.push(syntax.quote_identifier(&c.column_name));
        if matches!(c.value, TypedValue::Null) {
            vals.push("NULL".to_owned());
        } else {
            let p = syntax.bind_placeholder(param_idx);
            param_idx += 1;
            vals.push(p);
        }
    }
    let table_ref = syntax.qualify_object(target);
    if cols.is_empty() {
        syntax.emit_empty_insert_sql(&table_ref)
    } else {
        format!(
            "INSERT INTO {table_ref} ({}) VALUES ({});",
            cols.join(", "),
            vals.join(", ")
        )
    }
}

fn format_readable_insert(
    syntax: &dyn DialectSyntax,
    target: &tableray_domain::ObjectIdentity,
    ins: &tableray_domain::RowInsertDraft,
) -> String {
    let mut cols = Vec::new();
    let mut vals = Vec::new();
    for c in &ins.cells {
        if matches!(c.value, TypedValue::DbDefault) {
            continue;
        }
        cols.push(syntax.quote_identifier(&c.column_name));
        vals.push(syntax.format_preview_literal(&c.value));
    }
    let table_ref = syntax.qualify_object(target);
    if cols.is_empty() {
        syntax.emit_empty_insert_sql(&table_ref)
    } else {
        format!(
            "INSERT INTO {table_ref} ({}) VALUES ({});",
            cols.join(", "),
            vals.join(", ")
        )
    }
}
