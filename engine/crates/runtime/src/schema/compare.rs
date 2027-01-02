use std::collections::{BTreeMap, BTreeSet};

use tableray_domain::{
    ColumnDefaultKind, ColumnSchemaSpec, CompareSide, DatabaseSchemaSnapshot, DialectNormalizer,
    DialectSyntax, DiffCategory, DiffObjectKind, DiffSignificance, EngineError, ErrorCategory,
    ExecutionPhase, IndexKind, IndexSchemaSpec, KnownEffect, NormalizedColumnMeta,
    NormalizedColumnSpec, NormalizedDefaultKind, NormalizedIndexMeta, NormalizedIndexSpec,
    NormalizedTableMeta, NormalizedTableSpec, RenameCandidate, SchemaCompareOptions, SchemaDiff,
    SchemaDiffAction, SchemaDiffItem, SchemaPermissionGap, SchemaRiskLevel, SnapshotScopeKind,
    TableSchemaSnapshot, UncoveredDiffEntry, validate_compare_compatibility,
};

/// Deterministically computes a five-category `SchemaDiff` between `desired` and `target` snapshots
/// using the injected dialect-specific `DialectNormalizer` and `DialectSyntax` (`plan-m5.md §3.3.1`, `ADR-0012`, `ADR-0014`).
pub fn diff_snapshots(
    desired: &DatabaseSchemaSnapshot,
    target: &DatabaseSchemaSnapshot,
    normalizer: &dyn DialectNormalizer,
    syntax: &dyn DialectSyntax,
    options: &SchemaCompareOptions,
) -> Result<SchemaDiff, EngineError> {
    // Hard entry gate: same engine, same flavor, same major.minor, Tier 1/2 only (`ADR-0014`).
    let compatibility_warnings =
        validate_compare_compatibility(&desired.endpoint, &target.endpoint)?;

    if normalizer.engine_kind() != desired.endpoint.engine_kind {
        return Err(EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "注入的 DialectNormalizer（{}）与快照引擎（{}）不匹配。",
                normalizer.engine_kind().as_slug(),
                desired.endpoint.engine_kind.as_slug()
            ),
            "请检查引擎初始化时的方言适配器注册。",
        ));
    }

    let match_by_table_name_only = !syntax.uses_schema_namespace()
        || matches!(
            (&desired.scope, &target.scope),
            (
                SnapshotScopeKind::SingleSchema { .. },
                SnapshotScopeKind::SingleSchema { .. }
            ) | (
                SnapshotScopeKind::SingleTable { .. },
                SnapshotScopeKind::SingleTable { .. }
            )
        );

    let mut desired_tables: BTreeMap<String, &TableSchemaSnapshot> = BTreeMap::new();
    for tbl in &desired.tables {
        let key = table_match_key(tbl, match_by_table_name_only);
        desired_tables.insert(key, tbl);
    }

    let mut target_tables: BTreeMap<String, &TableSchemaSnapshot> = BTreeMap::new();
    for tbl in &target.tables {
        let key = table_match_key(tbl, match_by_table_name_only);
        target_tables.insert(key, tbl);
    }

    let mut additions: Vec<SchemaDiffItem> = Vec::new();
    let mut modifications: Vec<SchemaDiffItem> = Vec::new();
    let mut deletions: Vec<SchemaDiffItem> = Vec::new();
    let mut rename_candidates: Vec<RenameCandidate> = Vec::new();
    let mut uncovered_set: BTreeSet<UncoveredDiffEntry> = BTreeSet::new();

    // Database-level uncovered items from both sides
    for item in &desired.uncovered_items {
        uncovered_set.insert(UncoveredDiffEntry {
            source_side: CompareSide::Desired,
            table_key: None,
            category: item.category.clone(),
            name: item.name.clone(),
            reason: item.reason.clone(),
        });
    }
    for item in &target.uncovered_items {
        uncovered_set.insert(UncoveredDiffEntry {
            source_side: CompareSide::Target,
            table_key: None,
            category: item.category.clone(),
            name: item.name.clone(),
            reason: item.reason.clone(),
        });
    }

    let mut permission_gaps_set: BTreeSet<SchemaPermissionGap> = BTreeSet::new();
    for g in desired
        .permission_gaps
        .iter()
        .chain(target.permission_gaps.iter())
    {
        permission_gaps_set.insert(g.clone());
    }

    let all_keys: BTreeSet<String> = desired_tables
        .keys()
        .chain(target_tables.keys())
        .cloned()
        .collect();

    for table_key in all_keys {
        match (
            desired_tables.get(&table_key),
            target_tables.get(&table_key),
        ) {
            (Some(d_tbl), None) => {
                // Table exists only in desired -> CreateTable (Low risk, default selected)
                let schema_name = target
                    .endpoint
                    .schema
                    .clone()
                    .or_else(|| d_tbl.identity.schema.clone());
                additions.push(SchemaDiffItem {
                    diff_item_id: format!("tbl::{table_key}::create"),
                    table_key: table_key.clone(),
                    schema_name,
                    table_name: d_tbl.identity.object_name.clone(),
                    object_name: d_tbl.identity.object_name.clone(),
                    object_kind: DiffObjectKind::Table,
                    category: DiffCategory::Addition,
                    significance: DiffSignificance::Structural,
                    risk_level: SchemaRiskLevel::Low,
                    default_selected: true,
                    summary: format!(
                        "新建表 {}（{} 列，{} 个索引）",
                        d_tbl.identity.object_name,
                        d_tbl.columns.len(),
                        d_tbl.indexes.len()
                    ),
                    desired_summary: Some(format!(
                        "{} 列 / {} 索引",
                        d_tbl.columns.len(),
                        d_tbl.indexes.len()
                    )),
                    target_summary: Some("目标端不存在".to_owned()),
                    risk_reason: None,
                    affected_by_rename_candidate_id: None,
                    action: SchemaDiffAction::CreateTable {
                        desired_table: (*d_tbl).clone(),
                    },
                });
                collect_table_uncovered(
                    CompareSide::Desired,
                    &table_key,
                    &normalizer.normalize_table(d_tbl),
                    &mut uncovered_set,
                );
            }
            (None, Some(t_tbl)) => {
                // Table exists only in target -> DropTable (High risk, NEVER default selected)
                deletions.push(SchemaDiffItem {
                    diff_item_id: format!("tbl::{table_key}::drop"),
                    table_key: table_key.clone(),
                    schema_name: t_tbl.identity.schema.clone(),
                    table_name: t_tbl.identity.object_name.clone(),
                    object_name: t_tbl.identity.object_name.clone(),
                    object_kind: DiffObjectKind::Table,
                    category: DiffCategory::Deletion,
                    significance: DiffSignificance::Structural,
                    risk_level: SchemaRiskLevel::High,
                    default_selected: false,
                    summary: format!(
                        "删除目标端独有表 {}（{} 列）",
                        t_tbl.identity.object_name,
                        t_tbl.columns.len()
                    ),
                    desired_summary: Some("源端不存在".to_owned()),
                    target_summary: Some(format!(
                        "{} 列 / {} 索引",
                        t_tbl.columns.len(),
                        t_tbl.indexes.len()
                    )),
                    risk_reason: Some(
                        "删除整表属于不可逆高风险操作，默认不勾选；请确认是否需要保留目标端独有表。"
                            .to_owned(),
                    ),
                    affected_by_rename_candidate_id: None,
                    action: SchemaDiffAction::DropTable {
                        target_table: (*t_tbl).clone(),
                    },
                });
                collect_table_uncovered(
                    CompareSide::Target,
                    &table_key,
                    &normalizer.normalize_table(t_tbl),
                    &mut uncovered_set,
                );
            }
            (Some(d_tbl), Some(t_tbl)) => {
                let norm_d = normalizer.normalize_table(d_tbl);
                let norm_t = normalizer.normalize_table(t_tbl);
                diff_existing_table(
                    &table_key,
                    d_tbl,
                    t_tbl,
                    &norm_d,
                    &norm_t,
                    normalizer,
                    options,
                    &mut additions,
                    &mut modifications,
                    &mut deletions,
                    &mut rename_candidates,
                    &mut uncovered_set,
                );
            }
            (None, None) => {}
        }
    }

    // Apply optional metadata-only filter at diff output if requested.
    if options.filter_metadata_only {
        additions.retain(|i| i.significance != DiffSignificance::MetadataOnly);
        modifications.retain(|i| i.significance != DiffSignificance::MetadataOnly);
        deletions.retain(|i| i.significance != DiffSignificance::MetadataOnly);
    }

    // Enforce deterministic ordering across every output vector.
    additions.sort_by(|a, b| a.diff_item_id.cmp(&b.diff_item_id));
    modifications.sort_by(|a, b| a.diff_item_id.cmp(&b.diff_item_id));
    deletions.sort_by(|a, b| a.diff_item_id.cmp(&b.diff_item_id));
    rename_candidates.sort_by(|a, b| a.candidate_id.cmp(&b.candidate_id));

    Ok(SchemaDiff {
        desired_endpoint: desired.endpoint.clone(),
        target_endpoint: target.endpoint.clone(),
        desired_display: desired.display.clone(),
        target_display: target.display.clone(),
        desired_snapshot_id: desired.snapshot_id.clone(),
        target_snapshot_id: target.snapshot_id.clone(),
        desired_snapshot_revision: desired.snapshot_revision,
        target_snapshot_revision: target.snapshot_revision,
        desired_schema_digest: desired.schema_digest.clone(),
        target_schema_digest: target.schema_digest.clone(),
        scope: desired.scope.clone(),
        additions,
        modifications,
        deletions,
        rename_candidates,
        unsupported_or_uncovered: uncovered_set.into_iter().collect(),
        permission_gaps: permission_gaps_set.into_iter().collect(),
        compatibility_warnings,
    })
}

/// Checks whether a target-side `DropIndex` or desired-side `AddIndex` becomes redundant
/// after applying user-confirmed `RenameColumn` mappings (`old_col -> new_col`) on that table
/// (`plan-m5.md §3.3.1`).
pub(crate) fn is_index_redundant_after_renames(
    desired_table: Option<&TableSchemaSnapshot>,
    target_table: Option<&TableSchemaSnapshot>,
    normalizer: &dyn DialectNormalizer,
    confirmed_renames: &BTreeMap<String, String>,
    index_name: &str,
) -> bool {
    if confirmed_renames.is_empty() {
        return false;
    }
    let (Some(d_tbl), Some(t_tbl)) = (desired_table, target_table) else {
        return false;
    };
    let norm_d = normalizer.normalize_table(d_tbl);
    let norm_t = normalizer.normalize_table(t_tbl);

    let Some(d_idx) = norm_d.indexes.iter().find(|i| i.name == index_name) else {
        return false;
    };
    let Some(t_idx) = norm_t.indexes.iter().find(|i| i.name == index_name) else {
        return false;
    };

    let mut remapped_target = t_idx.clone();
    for kp in &mut remapped_target.key_parts {
        if let Some(ref mut col) = kp.column_name
            && let Some(new_col) = confirmed_renames.get(col.as_str())
        {
            *col = new_col.clone();
        }
    }
    for inc in &mut remapped_target.include_columns {
        if let Some(new_col) = confirmed_renames.get(inc.as_str()) {
            *inc = new_col.clone();
        }
    }

    indexes_semantically_equal(d_idx, &remapped_target)
}

/// Computes the deterministic table match key for a table snapshot.
pub(crate) fn table_match_key(tbl: &TableSchemaSnapshot, by_name_only: bool) -> String {
    if by_name_only {
        tbl.identity.object_name.clone()
    } else if let Some(schema) = &tbl.identity.schema {
        format!("{schema}.{}", tbl.identity.object_name)
    } else {
        tbl.identity.object_name.clone()
    }
}

#[allow(clippy::too_many_arguments)]
fn diff_existing_table(
    table_key: &str,
    d_tbl: &TableSchemaSnapshot,
    t_tbl: &TableSchemaSnapshot,
    norm_d: &NormalizedTableSpec,
    norm_t: &NormalizedTableSpec,
    normalizer: &dyn DialectNormalizer,
    _options: &SchemaCompareOptions,
    additions: &mut Vec<SchemaDiffItem>,
    modifications: &mut Vec<SchemaDiffItem>,
    deletions: &mut Vec<SchemaDiffItem>,
    rename_candidates: &mut Vec<RenameCandidate>,
    uncovered_set: &mut BTreeSet<UncoveredDiffEntry>,
) {
    let schema_name = t_tbl
        .identity
        .schema
        .clone()
        .or_else(|| d_tbl.identity.schema.clone());
    let table_name = d_tbl.identity.object_name.clone();

    collect_table_uncovered(CompareSide::Desired, table_key, norm_d, uncovered_set);
    collect_table_uncovered(CompareSide::Target, table_key, norm_t, uncovered_set);

    // 1. Existing table PRIMARY KEY structural changes -> UnsupportedOrUncovered (plan-m5.md §1.2)
    if norm_d.primary_key_columns != norm_t.primary_key_columns {
        uncovered_set.insert(UncoveredDiffEntry {
            source_side: CompareSide::Both,
            table_key: Some(table_key.to_owned()),
            category: "primary_key_change".to_owned(),
            name: format!("{table_key}.PRIMARY"),
            reason: format!(
                "已有表主键结构变化（源端：[{}] vs 目标端：[{}]）在 1.0 不自动生成迁移 DDL，请人工评审后处理。",
                norm_d.primary_key_columns.join(", "),
                norm_t.primary_key_columns.join(", ")
            ),
        });
    }

    // 2. CHECK constraints differences -> UnsupportedOrUncovered
    let d_checks: BTreeMap<&str, &str> = norm_d
        .check_constraints
        .iter()
        .map(|c| (c.name.as_str(), c.expression.as_str()))
        .collect();
    let t_checks: BTreeMap<&str, &str> = norm_t
        .check_constraints
        .iter()
        .map(|c| (c.name.as_str(), c.expression.as_str()))
        .collect();
    if d_checks != t_checks {
        let all_chk_names: BTreeSet<&str> =
            d_checks.keys().chain(t_checks.keys()).copied().collect();
        for chk_name in all_chk_names {
            if d_checks.get(chk_name) != t_checks.get(chk_name) {
                let side = match (
                    d_checks.contains_key(chk_name),
                    t_checks.contains_key(chk_name),
                ) {
                    (true, true) => CompareSide::Both,
                    (true, false) => CompareSide::Desired,
                    (false, true) => CompareSide::Target,
                    (false, false) => CompareSide::Both,
                };
                uncovered_set.insert(UncoveredDiffEntry {
                    source_side: side,
                    table_key: Some(table_key.to_owned()),
                    category: "check_constraint".to_owned(),
                    name: format!("{table_key}.{chk_name}"),
                    reason: "CHECK 约束差异在 1.0 不自动生成跨环境迁移 DDL。".to_owned(),
                });
            }
        }
    }

    // 3. Table-level metadata diff (comment / engine / charset / collation)
    diff_table_metadata(
        table_key,
        schema_name.as_deref(),
        &table_name,
        norm_d,
        norm_t,
        modifications,
    );

    // 4. Column-level diff & deterministic RenameCandidate matching (ordinal differences ignored!)
    let d_raw_cols: BTreeMap<&str, &ColumnSchemaSpec> =
        d_tbl.columns.iter().map(|c| (c.name.as_str(), c)).collect();
    let t_raw_cols: BTreeMap<&str, &ColumnSchemaSpec> =
        t_tbl.columns.iter().map(|c| (c.name.as_str(), c)).collect();
    let d_norm_cols: BTreeMap<&str, &NormalizedColumnSpec> = norm_d
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c))
        .collect();
    let t_norm_cols: BTreeMap<&str, &NormalizedColumnSpec> = norm_t
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c))
        .collect();

    let mut only_desired_cols: Vec<(&NormalizedColumnSpec, &ColumnSchemaSpec)> = Vec::new();
    let mut only_target_cols: Vec<(&NormalizedColumnSpec, &ColumnSchemaSpec)> = Vec::new();

    for (name, d_col) in &d_norm_cols {
        if let Some(t_col) = t_norm_cols.get(name) {
            if d_col.is_generated || t_col.is_generated {
                if !columns_semantically_equal(d_col, t_col) {
                    uncovered_set.insert(UncoveredDiffEntry {
                        source_side: CompareSide::Both,
                        table_key: Some(table_key.to_owned()),
                        category: "generated_column".to_owned(),
                        name: format!("{table_key}.{name}"),
                        reason: "生成列（GENERATED ALWAYS AS）差异在 1.0 不自动生成迁移 DDL。"
                            .to_owned(),
                    });
                }
                continue;
            }
            if let Some(item) = diff_common_column(
                table_key,
                schema_name.as_deref(),
                &table_name,
                d_raw_cols[name],
                t_raw_cols[name],
                d_col,
                t_col,
            ) {
                modifications.push(item);
            }
        } else if d_col.is_generated {
            uncovered_set.insert(UncoveredDiffEntry {
                source_side: CompareSide::Desired,
                table_key: Some(table_key.to_owned()),
                category: "generated_column".to_owned(),
                name: format!("{table_key}.{name}"),
                reason: "新增生成列在 1.0 不自动生成跨环境迁移 DDL。".to_owned(),
            });
        } else {
            only_desired_cols.push((d_col, d_raw_cols[name]));
        }
    }

    for (name, t_col) in &t_norm_cols {
        if !d_norm_cols.contains_key(name) {
            if t_col.is_generated {
                uncovered_set.insert(UncoveredDiffEntry {
                    source_side: CompareSide::Target,
                    table_key: Some(table_key.to_owned()),
                    category: "generated_column".to_owned(),
                    name: format!("{table_key}.{name}"),
                    reason: "目标端独有生成列在 1.0 不自动生成跨环境迁移 DDL。".to_owned(),
                });
            } else {
                only_target_cols.push((t_col, t_raw_cols[name]));
            }
        }
    }

    // Deterministic 1-to-1 greedy RenameCandidate matching
    let mut scored_pairs: Vec<(u32, String, String, usize, usize)> = Vec::new();
    for (ti, (t_norm, _)) in only_target_cols.iter().enumerate() {
        for (di, (d_norm, _)) in only_desired_cols.iter().enumerate() {
            let score = normalizer.column_rename_compatibility_score(t_norm, d_norm);
            if score > 0 {
                scored_pairs.push((score, t_norm.name.clone(), d_norm.name.clone(), ti, di));
            }
        }
    }
    scored_pairs.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });

    let mut matched_target: BTreeSet<usize> = BTreeSet::new();
    let mut matched_desired: BTreeSet<usize> = BTreeSet::new();
    let mut col_to_candidate_id: BTreeMap<String, String> = BTreeMap::new();

    for (score, old_name, new_name, ti, di) in scored_pairs {
        if matched_target.contains(&ti) || matched_desired.contains(&di) {
            continue;
        }
        matched_target.insert(ti);
        matched_desired.insert(di);

        let (t_norm, t_raw) = only_target_cols[ti];
        let (d_norm, d_raw) = only_desired_cols[di];
        let candidate_id = format!("rc::{table_key}::{old_name}->{new_name}");
        let also_alters = !columns_semantically_equal_ignoring_name(d_norm, t_norm);
        let risk_level = if also_alters && is_high_risk_column_change(d_norm, t_norm) {
            SchemaRiskLevel::High
        } else {
            SchemaRiskLevel::Medium
        };

        let affected_index_names =
            collect_indexes_referencing_columns(norm_d, norm_t, &old_name, &new_name);
        col_to_candidate_id.insert(old_name.clone(), candidate_id.clone());
        col_to_candidate_id.insert(new_name.clone(), candidate_id.clone());

        rename_candidates.push(RenameCandidate {
            candidate_id,
            table_key: table_key.to_owned(),
            schema_name: schema_name.clone(),
            table_name: table_name.clone(),
            old_column_name: old_name,
            new_column_name: new_name,
            old_column_summary: summarize_column(t_norm),
            new_column_summary: summarize_column(d_norm),
            dropped_column: t_raw.clone(),
            added_column: d_raw.clone(),
            dropped_normalized: t_norm.clone(),
            added_normalized: d_norm.clone(),
            compatibility_score: score,
            also_alters_definition: also_alters,
            risk_level,
            affected_index_names,
        });
    }

    // Remaining unmatched additions -> AddColumn
    for (di, (d_norm, d_raw)) in only_desired_cols.into_iter().enumerate() {
        if matched_desired.contains(&di) {
            continue;
        }
        additions.push(build_add_column_diff_item(
            table_key,
            schema_name.as_deref(),
            &table_name,
            d_raw,
            d_norm,
        ));
    }

    // Remaining unmatched deletions -> DropColumn
    for (ti, (t_norm, t_raw)) in only_target_cols.into_iter().enumerate() {
        if matched_target.contains(&ti) {
            continue;
        }
        deletions.push(build_drop_column_diff_item(
            table_key,
            schema_name.as_deref(),
            &table_name,
            t_raw,
            t_norm,
        ));
    }

    // 5. Index-level diff
    diff_table_indexes(
        table_key,
        schema_name.as_deref(),
        &table_name,
        d_tbl,
        t_tbl,
        norm_d,
        norm_t,
        &col_to_candidate_id,
        additions,
        modifications,
        deletions,
        uncovered_set,
    );
}

/// Builds a standalone `AddColumn` diff item (also reused when a `RenameCandidate` is split
/// via `RenameDecision::SeparateDropAndAdd`).
pub(crate) fn build_add_column_diff_item(
    table_key: &str,
    schema_name: Option<&str>,
    table_name: &str,
    d_raw: &ColumnSchemaSpec,
    d_norm: &NormalizedColumnSpec,
) -> SchemaDiffItem {
    let is_auto_or_identity = match &d_norm.dialect_meta {
        NormalizedColumnMeta::MySql { auto_increment, .. } => *auto_increment,
        NormalizedColumnMeta::Postgres { identity, .. } => identity.is_some(),
        NormalizedColumnMeta::Generic { extra, .. } => extra
            .as_deref()
            .is_some_and(|e| e.to_ascii_lowercase().contains("autoincrement")),
    };
    let not_null_no_default = !d_norm.nullable
        && matches!(d_norm.default_value, NormalizedDefaultKind::None)
        && !is_auto_or_identity;
    let (risk_level, default_selected, risk_reason) = if not_null_no_default {
        (
            SchemaRiskLevel::Medium,
            false,
            Some(
                "新增 NOT NULL 且无默认值的列在目标表已有数据时会执行失败，默认不勾选。".to_owned(),
            ),
        )
    } else {
        (SchemaRiskLevel::Low, true, None)
    };

    SchemaDiffItem {
        diff_item_id: format!("tbl::{table_key}::add_col::{}", d_raw.name),
        table_key: table_key.to_owned(),
        schema_name: schema_name.map(ToOwned::to_owned),
        table_name: table_name.to_owned(),
        object_name: d_raw.name.clone(),
        object_kind: DiffObjectKind::Column,
        category: DiffCategory::Addition,
        significance: DiffSignificance::Structural,
        risk_level,
        default_selected,
        summary: format!("新增列 {} ({})", d_raw.name, d_norm.canonical_type),
        desired_summary: Some(summarize_column(d_norm)),
        target_summary: Some("目标表无此列".to_owned()),
        risk_reason,
        affected_by_rename_candidate_id: None,
        action: SchemaDiffAction::AddColumn {
            desired_column: d_raw.clone(),
            desired_normalized: d_norm.clone(),
        },
    }
}

/// Builds a standalone `DropColumn` diff item (also reused when a `RenameCandidate` is split).
pub(crate) fn build_drop_column_diff_item(
    table_key: &str,
    schema_name: Option<&str>,
    table_name: &str,
    t_raw: &ColumnSchemaSpec,
    t_norm: &NormalizedColumnSpec,
) -> SchemaDiffItem {
    SchemaDiffItem {
        diff_item_id: format!("tbl::{table_key}::drop_col::{}", t_raw.name),
        table_key: table_key.to_owned(),
        schema_name: schema_name.map(ToOwned::to_owned),
        table_name: table_name.to_owned(),
        object_name: t_raw.name.clone(),
        object_kind: DiffObjectKind::Column,
        category: DiffCategory::Deletion,
        significance: DiffSignificance::Structural,
        risk_level: SchemaRiskLevel::High,
        default_selected: false,
        summary: format!(
            "删除目标表独有列 {} ({})",
            t_raw.name, t_norm.canonical_type
        ),
        desired_summary: Some("源表无此列".to_owned()),
        target_summary: Some(summarize_column(t_norm)),
        risk_reason: Some(
            "删除列属于不可逆高风险变更，列内历史数据将被永久清除，默认不勾选。".to_owned(),
        ),
        affected_by_rename_candidate_id: None,
        action: SchemaDiffAction::DropColumn {
            target_column: t_raw.clone(),
            target_normalized: t_norm.clone(),
        },
    }
}

/// Builds a `RenameColumn` diff item from an adjudicated `RenameCandidate`.
pub(crate) fn build_rename_column_diff_item(cand: &RenameCandidate) -> SchemaDiffItem {
    let type_changed =
        cand.added_normalized.canonical_type != cand.dropped_normalized.canonical_type;
    let nullable_changed = cand.added_normalized.nullable != cand.dropped_normalized.nullable;
    let default_changed =
        cand.added_normalized.default_value != cand.dropped_normalized.default_value;
    let comment_changed = cand.added_normalized.comment != cand.dropped_normalized.comment;
    let (charset_or_collation_changed, extra_changed) = diff_column_dialect_meta(
        &cand.added_normalized.dialect_meta,
        &cand.dropped_normalized.dialect_meta,
    );

    SchemaDiffItem {
        diff_item_id: format!(
            "tbl::{}::rename_col::{}->{}",
            cand.table_key, cand.old_column_name, cand.new_column_name
        ),
        table_key: cand.table_key.clone(),
        schema_name: cand.schema_name.clone(),
        table_name: cand.table_name.clone(),
        object_name: format!("{} -> {}", cand.old_column_name, cand.new_column_name),
        object_kind: DiffObjectKind::Column,
        category: DiffCategory::Modification,
        significance: DiffSignificance::Structural,
        risk_level: cand.risk_level,
        default_selected: false,
        summary: if cand.also_alters_definition {
            format!(
                "重命名列 {} → {} 并同步更新定义",
                cand.old_column_name, cand.new_column_name
            )
        } else {
            format!(
                "重命名列 {} → {}",
                cand.old_column_name, cand.new_column_name
            )
        },
        desired_summary: Some(cand.new_column_summary.clone()),
        target_summary: Some(cand.old_column_summary.clone()),
        risk_reason: Some(
            "列改名可能影响依赖旧列名的应用查询或视图；已由人工显式裁决为 RENAME COLUMN。"
                .to_owned(),
        ),
        affected_by_rename_candidate_id: Some(cand.candidate_id.clone()),
        action: SchemaDiffAction::RenameColumn {
            old_name: cand.old_column_name.clone(),
            new_name: cand.new_column_name.clone(),
            desired_column: cand.added_column.clone(),
            target_column: cand.dropped_column.clone(),
            desired_normalized: cand.added_normalized.clone(),
            target_normalized: cand.dropped_normalized.clone(),
            also_alters_definition: cand.also_alters_definition,
            type_changed,
            nullable_changed,
            default_changed,
            comment_changed,
            charset_or_collation_changed,
            extra_changed,
        },
    }
}

fn diff_table_metadata(
    table_key: &str,
    schema_name: Option<&str>,
    table_name: &str,
    norm_d: &NormalizedTableSpec,
    norm_t: &NormalizedTableSpec,
    modifications: &mut Vec<SchemaDiffItem>,
) {
    let comment_changed = norm_d.comment != norm_t.comment;
    let (
        desired_engine,
        target_engine,
        engine_changed,
        desired_charset,
        target_charset,
        charset_changed,
        desired_collation,
        target_collation,
        collation_changed,
    ) = match (&norm_d.table_meta, &norm_t.table_meta) {
        (
            NormalizedTableMeta::MySql {
                engine: de,
                charset: dcs,
                collation: dco,
                ..
            },
            NormalizedTableMeta::MySql {
                engine: te,
                charset: tcs,
                collation: tco,
                ..
            },
        ) => (
            de.clone(),
            te.clone(),
            de != te,
            dcs.clone(),
            tcs.clone(),
            dcs != tcs,
            dco.clone(),
            tco.clone(),
            dco != tco,
        ),
        _ => (None, None, false, None, None, false, None, None, false),
    };

    if !comment_changed && !engine_changed && !charset_changed && !collation_changed {
        return;
    }

    let metadata_only = !engine_changed;
    let (significance, risk_level, risk_reason) = if engine_changed {
        (
            DiffSignificance::Structural,
            SchemaRiskLevel::High,
            Some("修改表存储引擎会触发全表重建并改变事务语义，默认不勾选。".to_owned()),
        )
    } else {
        (DiffSignificance::MetadataOnly, SchemaRiskLevel::Low, None)
    };

    let mut parts = Vec::new();
    if comment_changed {
        parts.push("注释");
    }
    if engine_changed {
        parts.push("存储引擎");
    }
    if charset_changed {
        parts.push("默认字符集");
    }
    if collation_changed {
        parts.push("默认排序规则");
    }

    modifications.push(SchemaDiffItem {
        diff_item_id: format!("tbl::{table_key}::alter_meta"),
        table_key: table_key.to_owned(),
        schema_name: schema_name.map(ToOwned::to_owned),
        table_name: table_name.to_owned(),
        object_name: table_name.to_owned(),
        object_kind: DiffObjectKind::TableMeta,
        category: DiffCategory::Modification,
        significance,
        risk_level,
        default_selected: false,
        summary: format!("修改表属性（{}）", parts.join(" / ")),
        desired_summary: Some(format!(
            "comment={:?}, engine={:?}, charset={:?}, collation={:?}",
            norm_d.comment, desired_engine, desired_charset, desired_collation
        )),
        target_summary: Some(format!(
            "comment={:?}, engine={:?}, charset={:?}, collation={:?}",
            norm_t.comment, target_engine, target_charset, target_collation
        )),
        risk_reason,
        affected_by_rename_candidate_id: None,
        action: SchemaDiffAction::AlterTableMeta {
            desired_comment: norm_d.comment.clone(),
            target_comment: norm_t.comment.clone(),
            comment_changed,
            desired_engine,
            target_engine,
            engine_changed,
            desired_charset,
            target_charset,
            charset_changed,
            desired_collation,
            target_collation,
            collation_changed,
        },
    });
    let _ = metadata_only;
}

fn diff_common_column(
    table_key: &str,
    schema_name: Option<&str>,
    table_name: &str,
    d_raw: &ColumnSchemaSpec,
    t_raw: &ColumnSchemaSpec,
    d_norm: &NormalizedColumnSpec,
    t_norm: &NormalizedColumnSpec,
) -> Option<SchemaDiffItem> {
    let type_changed = d_norm.canonical_type != t_norm.canonical_type;
    let nullable_changed = d_norm.nullable != t_norm.nullable;
    let default_changed = d_norm.default_value != t_norm.default_value;
    let comment_changed = d_norm.comment != t_norm.comment;
    let (charset_or_collation_changed, extra_changed) =
        diff_column_dialect_meta(&d_norm.dialect_meta, &t_norm.dialect_meta);

    if !type_changed
        && !nullable_changed
        && !default_changed
        && !comment_changed
        && !charset_or_collation_changed
        && !extra_changed
    {
        return None;
    }

    let only_metadata = !type_changed && !nullable_changed && !default_changed && !extra_changed;
    let significance = if only_metadata {
        DiffSignificance::MetadataOnly
    } else {
        DiffSignificance::Structural
    };

    let (risk_level, risk_reason) = if is_high_risk_column_change(d_norm, t_norm) {
        (
            SchemaRiskLevel::High,
            Some(
                "列类型变更、长度缩窄或改为 NOT NULL 存在数据截断/校验失败风险，请先执行预检查询。"
                    .to_owned(),
            ),
        )
    } else if type_changed || nullable_changed || extra_changed {
        (
            SchemaRiskLevel::Medium,
            Some("修改列结构定义，请核对目标端业务兼容性。".to_owned()),
        )
    } else {
        (SchemaRiskLevel::Low, None)
    };

    let mut changed_labels = Vec::new();
    if type_changed {
        changed_labels.push("类型");
    }
    if nullable_changed {
        changed_labels.push("可空性");
    }
    if default_changed {
        changed_labels.push("默认值");
    }
    if charset_or_collation_changed {
        changed_labels.push("字符集/排序规则");
    }
    if extra_changed {
        changed_labels.push("附加属性");
    }
    if comment_changed {
        changed_labels.push("注释");
    }

    Some(SchemaDiffItem {
        diff_item_id: format!("tbl::{table_key}::alter_col::{}", d_raw.name),
        table_key: table_key.to_owned(),
        schema_name: schema_name.map(ToOwned::to_owned),
        table_name: table_name.to_owned(),
        object_name: d_raw.name.clone(),
        object_kind: DiffObjectKind::Column,
        category: DiffCategory::Modification,
        significance,
        risk_level,
        default_selected: false,
        summary: format!("修改列 {}（{}）", d_raw.name, changed_labels.join(" / ")),
        desired_summary: Some(summarize_column(d_norm)),
        target_summary: Some(summarize_column(t_norm)),
        risk_reason,
        affected_by_rename_candidate_id: None,
        action: SchemaDiffAction::AlterColumn {
            desired_column: d_raw.clone(),
            target_column: t_raw.clone(),
            desired_normalized: d_norm.clone(),
            target_normalized: t_norm.clone(),
            type_changed,
            nullable_changed,
            default_changed,
            comment_changed,
            charset_or_collation_changed,
            extra_changed,
        },
    })
}

#[allow(clippy::too_many_arguments)]
fn diff_table_indexes(
    table_key: &str,
    schema_name: Option<&str>,
    table_name: &str,
    d_tbl: &TableSchemaSnapshot,
    t_tbl: &TableSchemaSnapshot,
    norm_d: &NormalizedTableSpec,
    norm_t: &NormalizedTableSpec,
    col_to_candidate_id: &BTreeMap<String, String>,
    additions: &mut Vec<SchemaDiffItem>,
    modifications: &mut Vec<SchemaDiffItem>,
    deletions: &mut Vec<SchemaDiffItem>,
    uncovered_set: &mut BTreeSet<UncoveredDiffEntry>,
) {
    let d_raw_idx: BTreeMap<&str, &IndexSchemaSpec> = d_tbl
        .indexes
        .iter()
        .filter(|i| i.kind != IndexKind::Primary)
        .map(|i| (i.name.as_str(), i))
        .collect();
    let t_raw_idx: BTreeMap<&str, &IndexSchemaSpec> = t_tbl
        .indexes
        .iter()
        .filter(|i| i.kind != IndexKind::Primary)
        .map(|i| (i.name.as_str(), i))
        .collect();
    let d_norm_idx: BTreeMap<&str, &NormalizedIndexSpec> = norm_d
        .indexes
        .iter()
        .filter(|i| i.kind != IndexKind::Primary)
        .map(|i| (i.name.as_str(), i))
        .collect();
    let t_norm_idx: BTreeMap<&str, &NormalizedIndexSpec> = norm_t
        .indexes
        .iter()
        .filter(|i| i.kind != IndexKind::Primary)
        .map(|i| (i.name.as_str(), i))
        .collect();

    let all_idx_names: BTreeSet<&str> = d_norm_idx
        .keys()
        .chain(t_norm_idx.keys())
        .copied()
        .collect();

    for idx_name in all_idx_names {
        match (d_norm_idx.get(idx_name), t_norm_idx.get(idx_name)) {
            (Some(d_idx), None) => {
                if !d_idx.is_supported_for_migration {
                    uncovered_set.insert(UncoveredDiffEntry {
                        source_side: CompareSide::Desired,
                        table_key: Some(table_key.to_owned()),
                        category: "unsupported_index".to_owned(),
                        name: format!("{table_key}.{idx_name}"),
                        reason: d_idx
                            .unsupported_reason
                            .clone()
                            .unwrap_or_else(|| "该类型索引在 1.0 不自动生成迁移 DDL。".to_owned()),
                    });
                    continue;
                }
                let is_unique = d_idx.kind == IndexKind::Unique;
                let affected_rc = find_related_rename_candidate(d_idx, col_to_candidate_id);
                let (risk_level, default_selected, risk_reason) = if is_unique {
                    (
                        SchemaRiskLevel::Medium,
                        false,
                        Some(
                            "唯一索引在目标表存在重复键时会创建失败，请先执行重复键预检查询。"
                                .to_owned(),
                        ),
                    )
                } else if affected_rc.is_some() {
                    (
                        SchemaRiskLevel::Medium,
                        false,
                        Some("该索引引用了未裁决的候选改名列，请先完成改名裁决。".to_owned()),
                    )
                } else {
                    (SchemaRiskLevel::Low, true, None)
                };
                additions.push(SchemaDiffItem {
                    diff_item_id: format!("tbl::{table_key}::add_idx::{idx_name}"),
                    table_key: table_key.to_owned(),
                    schema_name: schema_name.map(ToOwned::to_owned),
                    table_name: table_name.to_owned(),
                    object_name: idx_name.to_owned(),
                    object_kind: DiffObjectKind::Index,
                    category: DiffCategory::Addition,
                    significance: DiffSignificance::Structural,
                    risk_level,
                    default_selected,
                    summary: format!(
                        "新增{}索引 {} ({})",
                        if is_unique { "唯一" } else { "常规" },
                        idx_name,
                        format_index_cols(d_idx)
                    ),
                    desired_summary: Some(summarize_index(d_idx)),
                    target_summary: Some("目标表无此索引".to_owned()),
                    risk_reason,
                    affected_by_rename_candidate_id: affected_rc,
                    action: SchemaDiffAction::AddIndex {
                        desired_index: d_raw_idx[idx_name].clone(),
                        desired_normalized: (*d_idx).clone(),
                    },
                });
            }
            (None, Some(t_idx)) => {
                if !t_idx.is_supported_for_migration {
                    uncovered_set.insert(UncoveredDiffEntry {
                        source_side: CompareSide::Target,
                        table_key: Some(table_key.to_owned()),
                        category: "unsupported_index".to_owned(),
                        name: format!("{table_key}.{idx_name}"),
                        reason: t_idx.unsupported_reason.clone().unwrap_or_else(|| {
                            "目标端存在 1.0 不支持自动迁移的特殊索引。".to_owned()
                        }),
                    });
                    continue;
                }
                let affected_rc = find_related_rename_candidate(t_idx, col_to_candidate_id);
                deletions.push(SchemaDiffItem {
                    diff_item_id: format!("tbl::{table_key}::drop_idx::{idx_name}"),
                    table_key: table_key.to_owned(),
                    schema_name: schema_name.map(ToOwned::to_owned),
                    table_name: table_name.to_owned(),
                    object_name: idx_name.to_owned(),
                    object_kind: DiffObjectKind::Index,
                    category: DiffCategory::Deletion,
                    significance: DiffSignificance::Structural,
                    risk_level: SchemaRiskLevel::Medium,
                    default_selected: false,
                    summary: format!(
                        "删除目标表独有索引 {} ({})",
                        idx_name,
                        format_index_cols(t_idx)
                    ),
                    desired_summary: Some("源表无此索引".to_owned()),
                    target_summary: Some(summarize_index(t_idx)),
                    risk_reason: Some(
                        "删除索引可能导致线上查询退化为全表扫描，默认不勾选。".to_owned(),
                    ),
                    affected_by_rename_candidate_id: affected_rc,
                    action: SchemaDiffAction::DropIndex {
                        target_index: t_raw_idx[idx_name].clone(),
                        target_normalized: (*t_idx).clone(),
                    },
                });
            }
            (Some(d_idx), Some(t_idx)) => {
                if !d_idx.is_supported_for_migration || !t_idx.is_supported_for_migration {
                    if !indexes_semantically_equal(d_idx, t_idx) {
                        uncovered_set.insert(UncoveredDiffEntry {
                            source_side: CompareSide::Both,
                            table_key: Some(table_key.to_owned()),
                            category: "unsupported_index".to_owned(),
                            name: format!("{table_key}.{idx_name}"),
                            reason: d_idx
                                .unsupported_reason
                                .clone()
                                .or_else(|| t_idx.unsupported_reason.clone())
                                .unwrap_or_else(|| {
                                    "部分/表达式/全文/空间索引差异在 1.0 不自动生成迁移 DDL。"
                                        .to_owned()
                                }),
                        });
                    }
                    continue;
                }
                if indexes_semantically_equal(d_idx, t_idx) {
                    continue;
                }

                let target_invalid = matches!(
                    t_idx.dialect_meta,
                    NormalizedIndexMeta::Postgres {
                        is_valid: false,
                        ..
                    }
                );
                let only_comment = d_idx.kind == t_idx.kind
                    && d_idx.method == t_idx.method
                    && d_idx.key_parts == t_idx.key_parts
                    && d_idx.include_columns == t_idx.include_columns
                    && d_idx.dialect_meta == t_idx.dialect_meta
                    && d_idx.comment != t_idx.comment;
                let only_visibility = d_idx.kind == t_idx.kind
                    && d_idx.method == t_idx.method
                    && d_idx.key_parts == t_idx.key_parts
                    && d_idx.include_columns == t_idx.include_columns
                    && d_idx.comment == t_idx.comment
                    && matches!(
                        (&d_idx.dialect_meta, &t_idx.dialect_meta),
                        (
                            NormalizedIndexMeta::MySql { .. },
                            NormalizedIndexMeta::MySql { .. }
                        )
                    )
                    && d_idx.dialect_meta != t_idx.dialect_meta;

                let affected_rc = find_related_rename_candidate(d_idx, col_to_candidate_id)
                    .or_else(|| find_related_rename_candidate(t_idx, col_to_candidate_id));

                let (significance, risk_level, risk_reason) = if target_invalid {
                    (
                        DiffSignificance::Structural,
                        SchemaRiskLevel::High,
                        Some(
                            "目标端同名索引当前处于 INVALID 损坏状态，需先删除后重建。".to_owned(),
                        ),
                    )
                } else if only_comment || only_visibility {
                    (DiffSignificance::MetadataOnly, SchemaRiskLevel::Low, None)
                } else {
                    (
                        DiffSignificance::Structural,
                        SchemaRiskLevel::Medium,
                        Some("修改索引将先执行 DROP INDEX 再重新构建索引。".to_owned()),
                    )
                };

                modifications.push(SchemaDiffItem {
                    diff_item_id: format!("tbl::{table_key}::mod_idx::{idx_name}"),
                    table_key: table_key.to_owned(),
                    schema_name: schema_name.map(ToOwned::to_owned),
                    table_name: table_name.to_owned(),
                    object_name: idx_name.to_owned(),
                    object_kind: DiffObjectKind::Index,
                    category: DiffCategory::Modification,
                    significance,
                    risk_level,
                    default_selected: false,
                    summary: if target_invalid {
                        format!("修复目标端 INVALID 索引 {idx_name}")
                    } else if only_comment {
                        format!("更新索引 {idx_name} 注释")
                    } else if only_visibility {
                        format!("调整索引 {idx_name} 可见性")
                    } else {
                        format!("重建索引 {idx_name}（定义发生变化）")
                    },
                    desired_summary: Some(summarize_index(d_idx)),
                    target_summary: Some(summarize_index(t_idx)),
                    risk_reason,
                    affected_by_rename_candidate_id: affected_rc,
                    action: SchemaDiffAction::ModifyIndex {
                        desired_index: d_raw_idx[idx_name].clone(),
                        target_index: t_raw_idx[idx_name].clone(),
                        desired_normalized: (*d_idx).clone(),
                        target_normalized: (*t_idx).clone(),
                    },
                });
            }
            (None, None) => {}
        }
    }
}

fn collect_table_uncovered(
    side: CompareSide,
    table_key: &str,
    norm: &NormalizedTableSpec,
    uncovered_set: &mut BTreeSet<UncoveredDiffEntry>,
) {
    for item in &norm.uncovered_items {
        uncovered_set.insert(UncoveredDiffEntry {
            source_side: side,
            table_key: Some(table_key.to_owned()),
            category: item.category.clone(),
            name: item.name.clone(),
            reason: item.reason.clone(),
        });
    }
}

fn collect_indexes_referencing_columns(
    norm_d: &NormalizedTableSpec,
    norm_t: &NormalizedTableSpec,
    old_col: &str,
    new_col: &str,
) -> Vec<String> {
    let mut set = BTreeSet::new();
    for idx in norm_d.indexes.iter().chain(norm_t.indexes.iter()) {
        if idx.kind == IndexKind::Primary {
            continue;
        }
        let refs_col = idx.key_parts.iter().any(|kp| {
            kp.column_name
                .as_deref()
                .is_some_and(|c| c == old_col || c == new_col)
        }) || idx
            .include_columns
            .iter()
            .any(|c| c == old_col || c == new_col);
        if refs_col {
            set.insert(idx.name.clone());
        }
    }
    set.into_iter().collect()
}

fn find_related_rename_candidate(
    idx: &NormalizedIndexSpec,
    col_to_candidate_id: &BTreeMap<String, String>,
) -> Option<String> {
    for kp in &idx.key_parts {
        if let Some(col) = kp.column_name.as_deref()
            && let Some(rc_id) = col_to_candidate_id.get(col)
        {
            return Some(rc_id.clone());
        }
    }
    for col in &idx.include_columns {
        if let Some(rc_id) = col_to_candidate_id.get(col) {
            return Some(rc_id.clone());
        }
    }
    None
}

fn diff_column_dialect_meta(a: &NormalizedColumnMeta, b: &NormalizedColumnMeta) -> (bool, bool) {
    match (a, b) {
        (
            NormalizedColumnMeta::MySql {
                charset: acs,
                collation: aco,
                auto_increment: aai,
                on_update_expression: aou,
                ..
            },
            NormalizedColumnMeta::MySql {
                charset: bcs,
                collation: bco,
                auto_increment: bai,
                on_update_expression: bou,
                ..
            },
        ) => (acs != bcs || aco != bco, aai != bai || aou != bou),
        (
            NormalizedColumnMeta::Postgres {
                collation: aco,
                identity: aid,
                ..
            },
            NormalizedColumnMeta::Postgres {
                collation: bco,
                identity: bid,
                ..
            },
        ) => (aco != bco, aid != bid),
        (
            NormalizedColumnMeta::Generic {
                extra: aex,
                generation_expression: agen,
                generation_kind: akind,
            },
            NormalizedColumnMeta::Generic {
                extra: bex,
                generation_expression: bgen,
                generation_kind: bkind,
            },
        ) => (false, aex != bex || agen != bgen || akind != bkind),
        _ => (false, true),
    }
}

fn columns_semantically_equal(a: &NormalizedColumnSpec, b: &NormalizedColumnSpec) -> bool {
    a.name == b.name && columns_semantically_equal_ignoring_name(a, b)
}

fn columns_semantically_equal_ignoring_name(
    a: &NormalizedColumnSpec,
    b: &NormalizedColumnSpec,
) -> bool {
    let (cs_diff, extra_diff) = diff_column_dialect_meta(&a.dialect_meta, &b.dialect_meta);
    a.canonical_type == b.canonical_type
        && a.nullable == b.nullable
        && a.default_value == b.default_value
        && a.comment == b.comment
        && !cs_diff
        && !extra_diff
}

fn indexes_semantically_equal(a: &NormalizedIndexSpec, b: &NormalizedIndexSpec) -> bool {
    a.kind == b.kind
        && a.method == b.method
        && a.key_parts == b.key_parts
        && a.include_columns == b.include_columns
        && a.comment == b.comment
        && a.dialect_meta == b.dialect_meta
}

fn is_high_risk_column_change(
    desired: &NormalizedColumnSpec,
    target: &NormalizedColumnSpec,
) -> bool {
    // NULL -> NOT NULL
    if target.nullable && !desired.nullable {
        return true;
    }
    // Cross type-family change
    if desired.type_family != target.type_family {
        return true;
    }
    // Character length narrowing (e.g. varchar(255) -> varchar(64), text -> varchar(64))
    if let Some(new_len) = desired.char_max_length {
        if let Some(old_len) = target.char_max_length
            && new_len < old_len
        {
            return true;
        }
        if matches!(
            target.canonical_type.as_str(),
            "text" | "mediumtext" | "longtext" | "tinytext"
        ) {
            return true;
        }
    }
    // Integer width or unsigned -> signed narrowing
    if desired.type_family == tableray_domain::NormalizedTypeFamily::Integer {
        let old_rank = integer_width_rank(&target.canonical_type);
        let new_rank = integer_width_rank(&desired.canonical_type);
        if let (Some(o), Some(n)) = (old_rank, new_rank)
            && n < o
        {
            return true;
        }
        if target.canonical_type.contains("unsigned")
            && !desired.canonical_type.contains("unsigned")
        {
            return true;
        }
    }
    // Decimal/numeric precision or scale narrowing
    if desired.type_family == tableray_domain::NormalizedTypeFamily::Decimal
        && let (Some((op, os)), Some((np, ns))) = (
            parse_decimal_precision_scale(&target.canonical_type),
            parse_decimal_precision_scale(&desired.canonical_type),
        )
        && (np < op || ns < os)
    {
        return true;
    }
    false
}

fn integer_width_rank(canonical: &str) -> Option<u8> {
    let base = canonical.split_whitespace().next().unwrap_or("");
    match base {
        "tinyint" => Some(1),
        "smallint" => Some(2),
        "mediumint" => Some(3),
        "int" | "integer" => Some(4),
        "bigint" => Some(5),
        _ => None,
    }
}

fn parse_decimal_precision_scale(canonical: &str) -> Option<(u32, u32)> {
    let open = canonical.find('(')?;
    let close = canonical[open..].find(')')?;
    let inner = &canonical[open + 1..open + close];
    let mut parts = inner.split(',');
    let p = parts.next()?.trim().parse::<u32>().ok()?;
    let s = parts
        .next()
        .and_then(|v| v.trim().parse::<u32>().ok())
        .unwrap_or(0);
    Some((p, s))
}

fn summarize_column(col: &NormalizedColumnSpec) -> String {
    let null_str = if col.nullable { "NULL" } else { "NOT NULL" };
    let def_str = match &col.default_value {
        NormalizedDefaultKind::None => String::new(),
        NormalizedDefaultKind::Null => " DEFAULT NULL".to_owned(),
        NormalizedDefaultKind::Literal(v) => format!(" DEFAULT '{v}'"),
        NormalizedDefaultKind::Expression(e) => format!(" DEFAULT {e}"),
    };
    let comment_str = col
        .comment
        .as_deref()
        .map(|c| format!(" /* {c} */"))
        .unwrap_or_default();
    format!(
        "{}: {} {null_str}{def_str}{comment_str}",
        col.name, col.canonical_type
    )
}

fn summarize_index(idx: &NormalizedIndexSpec) -> String {
    let kind_str = match idx.kind {
        IndexKind::Primary => "PRIMARY",
        IndexKind::Unique => "UNIQUE",
        IndexKind::Regular => "INDEX",
        IndexKind::Fulltext => "FULLTEXT",
        IndexKind::Spatial => "SPATIAL",
    };
    let invalid_tag = if matches!(
        idx.dialect_meta,
        NormalizedIndexMeta::Postgres {
            is_valid: false,
            ..
        }
    ) {
        " [INVALID]"
    } else {
        ""
    };
    format!(
        "{kind_str} {} USING {} ({}){invalid_tag}",
        idx.name,
        idx.method,
        format_index_cols(idx)
    )
}

fn format_index_cols(idx: &NormalizedIndexSpec) -> String {
    idx.key_parts
        .iter()
        .map(|kp| {
            let base = kp
                .column_name
                .as_deref()
                .or(kp.expression.as_deref())
                .unwrap_or("?");
            match kp.prefix_length {
                Some(len) => format!("{base}({len})"),
                None => base.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[allow(dead_code)]
fn _column_default_is_none(def: &ColumnDefaultKind) -> bool {
    matches!(def, ColumnDefaultKind::None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::{
        CompareEndpointDisplay, CompareEndpointIdentity, ConnectionId, DATABASE_SCHEMA_SNAPSHOT_V1,
        DialectColumnMeta, DialectIndexMeta, DialectTableMeta, EnvironmentTag, IndexKeyPart,
        IndexSortDirection, NormalizedTypeFamily, ObjectIdentity, ObjectType, SafetyProfile,
        SqlLexerProfile, TypedValue, UncoveredSchemaItem, quote_mysql_ident,
    };

    struct TestMySqlSyntax;
    impl DialectSyntax for TestMySqlSyntax {
        fn engine_kind(&self) -> tableray_domain::EngineKind {
            tableray_domain::EngineKind::MySql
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
        fn sample_preview_create_table_sql(&self) -> &'static str {
            "CREATE TABLE `orders` (`id` bigint);"
        }
    }

    struct TestMySqlNormalizer;

    impl DialectNormalizer for TestMySqlNormalizer {
        fn engine_kind(&self) -> tableray_domain::EngineKind {
            tableray_domain::EngineKind::MySql
        }

        fn normalize_table(&self, snapshot: &TableSchemaSnapshot) -> NormalizedTableSpec {
            let columns = snapshot
                .columns
                .iter()
                .map(|c| {
                    let lower = c.data_type.to_ascii_lowercase();
                    let (family, max_len) = if lower.starts_with("varchar(") {
                        let len = lower
                            .trim_start_matches("varchar(")
                            .trim_end_matches(')')
                            .parse::<u32>()
                            .ok();
                        (NormalizedTypeFamily::String, len)
                    } else if lower.contains("int") {
                        (NormalizedTypeFamily::Integer, None)
                    } else if lower.contains("date") || lower.contains("time") {
                        (NormalizedTypeFamily::DateTime, None)
                    } else {
                        (NormalizedTypeFamily::Other, None)
                    };
                    NormalizedColumnSpec {
                        ordinal: c.ordinal,
                        name: c.name.clone(),
                        canonical_type: lower,
                        raw_type: c.data_type.clone(),
                        type_family: family,
                        char_max_length: max_len,
                        nullable: c.nullable,
                        default_value: match &c.default_value {
                            ColumnDefaultKind::None => NormalizedDefaultKind::None,
                            ColumnDefaultKind::Null => NormalizedDefaultKind::Null,
                            ColumnDefaultKind::Literal(v) => {
                                NormalizedDefaultKind::Literal(v.clone())
                            }
                            ColumnDefaultKind::Expression(e) => {
                                NormalizedDefaultKind::Expression(e.clone())
                            }
                        },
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
                    }
                })
                .collect();

            let indexes = snapshot
                .indexes
                .iter()
                .map(|i| NormalizedIndexSpec {
                    name: i.name.clone(),
                    kind: i.kind,
                    method: i.method.to_ascii_lowercase(),
                    key_parts: i
                        .key_parts
                        .iter()
                        .map(|kp| tableray_domain::NormalizedIndexKeyPart {
                            ordinal: kp.ordinal,
                            column_name: kp.column_name.clone(),
                            expression: kp.expression.clone(),
                            direction: kp.direction,
                            prefix_length: kp.prefix_length,
                            nulls_order: kp.nulls_order.clone(),
                        })
                        .collect(),
                    include_columns: i.include_columns.clone(),
                    comment: i.comment.clone(),
                    dialect_meta: NormalizedIndexMeta::MySql { is_visible: true },
                    is_supported_for_migration: true,
                    unsupported_reason: None,
                })
                .collect();

            let pk_cols = snapshot
                .columns
                .iter()
                .filter(|c| c.is_primary_key)
                .map(|c| c.name.clone())
                .collect();

            NormalizedTableSpec {
                schema: snapshot.identity.schema.clone(),
                table_name: snapshot.identity.object_name.clone(),
                comment: snapshot.comment.clone(),
                columns,
                indexes,
                primary_key_columns: pk_cols,
                foreign_keys: snapshot.foreign_keys.clone(),
                check_constraints: snapshot.check_constraints.clone(),
                triggers: snapshot.triggers.clone(),
                table_meta: NormalizedTableMeta::MySql {
                    engine: Some("innodb".to_owned()),
                    charset: Some("utf8mb4".to_owned()),
                    collation: Some("utf8mb4_0900_ai_ci".to_owned()),
                    row_format: Some("dynamic".to_owned()),
                    is_partitioned: false,
                },
                uncovered_items: snapshot.uncovered_items.clone(),
            }
        }

        fn are_columns_rename_compatible(
            &self,
            dropped: &NormalizedColumnSpec,
            added: &NormalizedColumnSpec,
        ) -> bool {
            dropped.type_family == added.type_family
                && dropped.type_family != NormalizedTypeFamily::Other
        }
    }

    fn mk_col(
        ordinal: u32,
        name: &str,
        data_type: &str,
        nullable: bool,
        pk: bool,
    ) -> ColumnSchemaSpec {
        ColumnSchemaSpec {
            ordinal,
            name: name.to_owned(),
            data_type: data_type.to_owned(),
            nullable,
            default_value: ColumnDefaultKind::None,
            is_primary_key: pk,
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
        db: &str,
        version: &str,
        engine_kind: tableray_domain::EngineKind,
        tables: Vec<TableSchemaSnapshot>,
    ) -> DatabaseSchemaSnapshot {
        DatabaseSchemaSnapshot {
            schema_v: DATABASE_SCHEMA_SNAPSHOT_V1,
            snapshot_id: format!("snap_{conn_id}"),
            endpoint: CompareEndpointIdentity {
                connection_id: ConnectionId(conn_id.to_owned()),
                config_revision: 1,
                account_context: "dev".to_owned(),
                engine_kind,
                server_version: version.to_owned(),
                database: db.to_owned(),
                schema: None,
            },
            display: CompareEndpointDisplay {
                connection_name: conn_id.to_owned(),
                environment_tag: EnvironmentTag::dev(),
                safety_profile: SafetyProfile::Standard,
            },
            scope: SnapshotScopeKind::WholeDatabase,
            snapshot_revision: 1,
            schema_digest: "digest".to_owned(),
            captured_at: "2027-01-01T00:00:00Z".to_owned(),
            tables,
            uncovered_items: Vec::new(),
            permission_gaps: Vec::new(),
        }
    }

    fn mk_table(
        db: &str,
        name: &str,
        cols: Vec<ColumnSchemaSpec>,
        indexes: Vec<IndexSchemaSpec>,
        auto_inc: u64,
        comment: Option<&str>,
    ) -> TableSchemaSnapshot {
        TableSchemaSnapshot {
            identity: ObjectIdentity {
                connection_id: ConnectionId("conn".to_owned()),
                config_revision: 1,
                account_context: "dev".to_owned(),
                database: db.to_owned(),
                schema: None,
                object_type: ObjectType::Table,
                object_name: name.to_owned(),
            },
            engine_kind: tableray_domain::EngineKind::MySql,
            server_version: "8.4.4".to_owned(),
            snapshot_revision: 1,
            schema_digest: "tbl_digest".to_owned(),
            captured_at: "2027-01-01T00:00:00Z".to_owned(),
            comment: comment.map(ToOwned::to_owned),
            columns: cols,
            indexes,
            foreign_keys: Vec::new(),
            check_constraints: Vec::new(),
            triggers: Vec::new(),
            table_meta: DialectTableMeta::MySql {
                engine: Some("InnoDB".to_owned()),
                charset: Some("utf8mb4".to_owned()),
                collation: Some("utf8mb4_0900_ai_ci".to_owned()),
                row_format: Some("Dynamic".to_owned()),
                auto_increment: Some(auto_inc),
                is_partitioned: false,
            },
            raw_ddl: String::new(),
            uncovered_items: vec![UncoveredSchemaItem {
                category: "foreign_key".to_owned(),
                name: "fk_orders_user".to_owned(),
                reason: "外键不自动迁移".to_owned(),
            }],
        }
    }

    #[test]
    fn rejects_cross_dialect_and_cross_major_minor_versions() {
        let d = mk_snap(
            "dev",
            "db",
            "8.4.4",
            tableray_domain::EngineKind::MySql,
            vec![],
        );
        let t_pg = mk_snap(
            "pg",
            "db",
            "17.2",
            tableray_domain::EngineKind::Postgres,
            vec![],
        );
        assert!(
            diff_snapshots(
                &d,
                &t_pg,
                &TestMySqlNormalizer,
                &TestMySqlSyntax,
                &SchemaCompareOptions::default()
            )
            .is_err()
        );

        let t_old_mysql = mk_snap(
            "old",
            "db",
            "8.0.36",
            tableray_domain::EngineKind::MySql,
            vec![],
        );
        assert!(
            diff_snapshots(
                &d,
                &t_old_mysql,
                &TestMySqlNormalizer,
                &TestMySqlSyntax,
                &SchemaCompareOptions::default()
            )
            .is_err()
        );
    }

    #[test]
    fn ignores_column_ordinal_and_auto_increment_noise() {
        let t1 = mk_table(
            "dev",
            "orders",
            vec![
                mk_col(0, "id", "bigint", false, true),
                mk_col(1, "status", "varchar(32)", false, false),
            ],
            vec![],
            10,
            None,
        );
        let t2 = mk_table(
            "test",
            "orders",
            vec![
                mk_col(0, "status", "varchar(32)", false, false),
                mk_col(1, "id", "bigint", false, true),
            ],
            vec![],
            99999,
            None,
        );
        let d = mk_snap(
            "dev",
            "dev",
            "8.4.4",
            tableray_domain::EngineKind::MySql,
            vec![t1],
        );
        let t = mk_snap(
            "test",
            "test",
            "8.4.5",
            tableray_domain::EngineKind::MySql,
            vec![t2],
        );
        let diff = diff_snapshots(
            &d,
            &t,
            &TestMySqlNormalizer,
            &TestMySqlSyntax,
            &SchemaCompareOptions::default(),
        )
        .unwrap();
        assert!(diff.additions.is_empty());
        assert!(diff.modifications.is_empty());
        assert!(diff.deletions.is_empty());
        assert!(diff.rename_candidates.is_empty());
    }

    #[test]
    fn matches_rename_candidates_and_computes_index_redundancy_and_default_selection() {
        let desired_tbl = mk_table(
            "dev",
            "orders",
            vec![
                mk_col(0, "id", "bigint", false, true),
                mk_col(1, "order_note", "varchar(128)", true, false), // compatible with old `note`
                mk_col(2, "remark", "varchar(255)", true, false),     // unmatched low-risk addition
                mk_col(3, "created_at", "datetime", true, false),
            ],
            vec![IndexSchemaSpec {
                name: "idx_orders_note".to_owned(),
                kind: IndexKind::Regular,
                method: "BTREE".to_owned(),
                key_parts: vec![IndexKeyPart {
                    ordinal: 0,
                    column_name: Some("order_note".to_owned()),
                    expression: None,
                    direction: IndexSortDirection::Asc,
                    prefix_length: None,
                    nulls_order: None,
                }],
                include_columns: vec![],
                comment: None,
                dialect_meta: DialectIndexMeta::MySql { is_visible: true },
            }],
            100,
            Some("新注释"),
        );

        let target_tbl = mk_table(
            "test",
            "orders",
            vec![
                mk_col(0, "id", "bigint", false, true),
                mk_col(1, "note", "varchar(64)", true, false),
                mk_col(2, "legacy_code", "bigint", true, false), // unmatched deletion (incompatible with remark!)
                mk_col(3, "created_at", "datetime", true, false),
            ],
            vec![IndexSchemaSpec {
                name: "idx_orders_note".to_owned(),
                kind: IndexKind::Regular,
                method: "BTREE".to_owned(),
                key_parts: vec![IndexKeyPart {
                    ordinal: 0,
                    column_name: Some("note".to_owned()),
                    expression: None,
                    direction: IndexSortDirection::Asc,
                    prefix_length: None,
                    nulls_order: None,
                }],
                include_columns: vec![],
                comment: None,
                dialect_meta: DialectIndexMeta::MySql { is_visible: true },
            }],
            5000,
            Some("旧注释"),
        );

        let d = mk_snap(
            "dev",
            "dev",
            "8.4.4",
            tableray_domain::EngineKind::MySql,
            vec![desired_tbl.clone()],
        );
        let t = mk_snap(
            "test",
            "test",
            "8.4.4",
            tableray_domain::EngineKind::MySql,
            vec![target_tbl.clone()],
        );
        let diff = diff_snapshots(
            &d,
            &t,
            &TestMySqlNormalizer,
            &TestMySqlSyntax,
            &SchemaCompareOptions::default(),
        )
        .unwrap();

        // `note` -> `order_note` paired as RenameCandidate
        assert_eq!(diff.rename_candidates.len(), 1);
        assert_eq!(diff.rename_candidates[0].old_column_name, "note");
        assert_eq!(diff.rename_candidates[0].new_column_name, "order_note");
        assert_eq!(
            diff.rename_candidates[0].affected_index_names,
            vec!["idx_orders_note".to_owned()]
        );

        // `remark` is default_selected = true (Low risk addition)
        assert_eq!(diff.additions.len(), 1);
        assert_eq!(diff.additions[0].object_name, "remark");
        assert!(diff.additions[0].default_selected);

        // `legacy_code` is High risk deletion, default_selected = false
        assert_eq!(diff.deletions.len(), 1);
        assert_eq!(diff.deletions[0].object_name, "legacy_code");
        assert!(!diff.deletions[0].default_selected);

        // Table comment diff is MetadataOnly
        let meta_mod = diff
            .modifications
            .iter()
            .find(|m| m.object_kind == DiffObjectKind::TableMeta)
            .expect("table meta diff");
        assert_eq!(meta_mod.significance, DiffSignificance::MetadataOnly);

        // Metadata filter removes MetadataOnly diff
        let filtered = diff_snapshots(
            &d,
            &t,
            &TestMySqlNormalizer,
            &TestMySqlSyntax,
            &SchemaCompareOptions {
                filter_metadata_only: true,
            },
        )
        .unwrap();
        assert!(
            filtered
                .modifications
                .iter()
                .all(|m| m.significance != DiffSignificance::MetadataOnly)
        );

        // After confirming rename `note -> order_note`, `idx_orders_note` is redundant!
        let mut confirmed = BTreeMap::new();
        confirmed.insert("note".to_owned(), "order_note".to_owned());
        assert!(is_index_redundant_after_renames(
            Some(&desired_tbl),
            Some(&target_tbl),
            &TestMySqlNormalizer,
            &confirmed,
            "idx_orders_note"
        ));
    }
}
