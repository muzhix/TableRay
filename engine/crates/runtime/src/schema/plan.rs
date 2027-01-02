use tableray_domain::{
    CREATE_TABLE_BASE_DIGEST, CapabilityLevel, CapabilityMatrix, CreateTableDraft,
    DdlExecutionEligibility, DialectDdlPlanner, EngineError, ErrorCategory, ExecutionPhase,
    KnownEffect, SafetyProfile, SchemaRiskLevel, SingleTableDdlPlan, TableSchemaDraft,
    validate_sql_identifier,
};

/// Deterministically compiles a local `TableSchemaDraft` into an immutable `SingleTableDdlPlan`
/// using the injected `DialectDdlPlanner` SPI (`blueprint.md §7.2`, `ADR-0014`).
pub fn build_single_table_ddl_plan(
    planner: &dyn DialectDdlPlanner,
    draft: &TableSchemaDraft,
    safety_profile: SafetyProfile,
    cached_capabilities: Option<&CapabilityMatrix>,
) -> Result<SingleTableDdlPlan, EngineError> {
    if planner.engine_kind() != draft.engine_kind {
        return Err(EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "注入的 DialectDdlPlanner（{}）与草稿引擎（{}）不匹配。",
                planner.engine_kind().as_slug(),
                draft.engine_kind.as_slug()
            ),
            "请检查核心引擎初始化配置。",
        ));
    }

    validate_sql_identifier(&draft.target.database, "database")?;
    if let Some(schema) = &draft.target.schema {
        validate_sql_identifier(schema, "schema")?;
    }
    validate_sql_identifier(&draft.target.object_name, "table")?;

    let server_version = cached_capabilities.and_then(|c| c.parsed_version.as_ref());
    let features = cached_capabilities.map(|c| &c.features);
    let compiled = planner.compile_alter_table_steps(None, draft, server_version, features)?;

    if compiled.steps.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "当前结构草稿没有可生成的变更。",
            "请先在结构或索引视图中添加变更后再预览或提交。",
        ));
    }

    let overall_risk = compiled
        .steps
        .iter()
        .map(|s| s.risk_level)
        .max()
        .unwrap_or(SchemaRiskLevel::Low);

    let ddl_blocked_by_tier =
        cached_capabilities.is_some_and(|c| !c.single_table_ddl.is_writable());

    let eligibility = if safety_profile == SafetyProfile::ReadOnlyGuard || ddl_blocked_by_tier {
        DdlExecutionEligibility::BlockedByPolicy
    } else if compiled.steps.iter().any(|s| s.requires_confirmation) {
        DdlExecutionEligibility::ConfirmRequired
    } else {
        DdlExecutionEligibility::DirectLowRisk
    };

    let mut uncovered_warnings = compiled.warnings;
    if let Some(caps) = cached_capabilities
        && !caps.single_table_ddl.is_writable()
    {
        let notice = match &caps.single_table_ddl {
            CapabilityLevel::Unavailable { reason } => reason.clone(),
            _ => format!(
                "当前服务端 {} 处于兼容降级模式（Tier 2），单表 DDL 封顶为仅计划（可设计预览与复制 SQL，禁止在线直执）。",
                caps.server_version
            ),
        };
        if !uncovered_warnings.contains(&notice) {
            uncovered_warnings.push(notice);
        }
    }

    let combined_sql = compiled
        .steps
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
        post_apply_target: compiled.post_apply_target,
        engine_kind: draft.engine_kind,
        base_snapshot_revision: draft.base_snapshot_revision,
        base_schema_digest: draft.base_schema_digest.clone(),
        eligibility,
        overall_risk,
        transaction_notice: compiled.transaction_notice,
        steps: compiled.steps,
        combined_sql,
        uncovered_warnings,
    })
}

/// Deterministically compiles a `CreateTableDraft` into an immutable `SingleTableDdlPlan`
/// using the injected `DialectDdlPlanner` SPI (`blueprint.md §7.2`, `ADR-0014`).
pub fn build_create_table_ddl_plan(
    planner: &dyn DialectDdlPlanner,
    draft: &CreateTableDraft,
    safety_profile: SafetyProfile,
    cached_capabilities: Option<&CapabilityMatrix>,
) -> Result<SingleTableDdlPlan, EngineError> {
    if planner.engine_kind() != draft.engine_kind {
        return Err(EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "注入的 DialectDdlPlanner（{}）与建表草稿引擎（{}）不匹配。",
                planner.engine_kind().as_slug(),
                draft.engine_kind.as_slug()
            ),
            "请检查核心引擎初始化配置。",
        ));
    }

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

    let server_version = cached_capabilities.and_then(|c| c.parsed_version.as_ref());
    let features = cached_capabilities.map(|c| &c.features);
    let compiled = planner.compile_create_table_steps(draft, server_version, features)?;

    let combined_sql = compiled
        .steps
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

    let ddl_blocked_by_tier =
        cached_capabilities.is_some_and(|c| !c.single_table_ddl.is_writable());

    let eligibility = if safety_profile == SafetyProfile::ReadOnlyGuard || ddl_blocked_by_tier {
        DdlExecutionEligibility::BlockedByPolicy
    } else {
        DdlExecutionEligibility::DirectLowRisk
    };

    let mut uncovered_warnings = compiled.warnings;
    if let Some(caps) = cached_capabilities
        && !caps.single_table_ddl.is_writable()
    {
        let notice = match &caps.single_table_ddl {
            CapabilityLevel::Unavailable { reason } => reason.clone(),
            _ => format!(
                "当前服务端 {} 处于兼容降级模式（Tier 2），单表 DDL 封顶为仅计划（可设计预览与复制 SQL，禁止在线直执）。",
                caps.server_version
            ),
        };
        if !uncovered_warnings.contains(&notice) {
            uncovered_warnings.push(notice);
        }
    }

    Ok(SingleTableDdlPlan {
        plan_id: format!("plan_{}", ulid::Ulid::new()),
        target: draft.target.clone(),
        post_apply_target: compiled.post_apply_target,
        engine_kind: draft.engine_kind,
        base_snapshot_revision: 0,
        base_schema_digest: CREATE_TABLE_BASE_DIGEST.to_owned(),
        overall_risk: SchemaRiskLevel::Low,
        eligibility,
        transaction_notice: compiled.transaction_notice,
        steps: compiled.steps,
        combined_sql,
        uncovered_warnings,
    })
}
