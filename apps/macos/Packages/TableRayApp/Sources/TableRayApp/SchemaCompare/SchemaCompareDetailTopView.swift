import SwiftUI

/// Right-top inspection pane: dual-endpoint structured definition Diff for normal items,
/// or explicit 3-way human adjudication card for `RenameCandidate` (`plan-m5.md §3.5.2`).
public struct SchemaCompareDetailTopView: View {
    @Bindable public var viewModel: SchemaCompareViewModel

    public init(viewModel: SchemaCompareViewModel) {
        self.viewModel = viewModel
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
                switch viewModel.activeSelection {
                case let .diffItem(itemId):
                    if let item = viewModel.diff?.allItems.first(where: { $0.diffItemId == itemId }) {
                        SchemaCompareDiffDetailCard(item: item, viewModel: viewModel)
                    } else {
                        placeholderHint
                    }
                case let .renameCandidate(candId):
                    if let cand = viewModel.diff?.renameCandidates.first(where: { $0.candidateId == candId }) {
                        SchemaCompareRenameCardView(candidate: cand, viewModel: viewModel)
                    } else {
                        placeholderHint
                    }
                case .uncoveredSummary:
                    uncoveredExplanationCard
                case .permissionGapsSummary:
                    permissionGapExplanationCard
                case .none:
                    placeholderHint
                }
            }
            .padding(SemanticTokens.spacingMD)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(SemanticTokens.canvasSurface)
    }

    private var uncoveredExplanationCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("1.0 未覆盖对象汇总（共 \(viewModel.diff?.unsupportedOrUncovered.count ?? 0) 项）")
                .font(.headline)
            Text(
                "视图、触发器、外键、存储过程/函数、分区、PG 枚举/扩展/RLS、部分或表达式索引等对象不自动生成 DDL，"
                    + "均已在下方「未处理与未覆盖清单」及导出脚本注释块中完整列出。"
            )
            .font(.callout)
            .foregroundStyle(SemanticTokens.secondaryText)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 8))
    }

    private var permissionGapExplanationCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("权限缺口汇总（共 \(viewModel.diff?.permissionGaps.count ?? 0) 项）")
                .font(.headline)
            Text("快照采集期间因当前账号权限不足而跳过的 Schema 或字典对象绝不会静默误判为“已删除”，请在下方清单核对所需权限。")
                .font(.callout)
                .foregroundStyle(SemanticTokens.secondaryText)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 8))
    }

    private var placeholderHint: some View {
        Text("在左侧差异树选择任意表差异或候选改名项以审查双端结构对照。")
            .font(.callout)
            .foregroundStyle(SemanticTokens.secondaryText)
            .frame(maxWidth: .infinity, alignment: .center)
            .padding(.vertical, 24)
    }
}

private struct SchemaCompareDiffDetailCard: View {
    let item: AppSchemaDiffItem
    @Bindable var viewModel: SchemaCompareViewModel

    var body: some View {
        let isSelected = viewModel.selectedItemIds.contains(item.diffItemId)
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            HStack(spacing: SemanticTokens.spacingSM) {
                Text(item.tableKey)
                    .font(.system(size: 13, weight: .semibold, design: .monospaced))
                Text("·")
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Text(item.summary)
                    .font(.system(size: 13, weight: .medium))
                Spacer()
                Toggle(
                    isOn: Binding(
                        get: { isSelected },
                        set: { _ in viewModel.toggleDiffItemSelection(item.diffItemId) }
                    )
                ) {
                    Text(isSelected ? "已纳入迁移脚本" : "未纳入脚本")
                        .font(.system(size: 12, weight: .medium))
                }
                .toggleStyle(.checkbox)
            }

            if let reason = item.riskReason {
                riskCallout(reason: reason)
            }

            if let renameRef = item.affectedByRenameCandidateId {
                HStack(spacing: 6) {
                    Image(systemName: "info.circle.fill")
                        .foregroundStyle(SemanticTokens.interactiveAccent)
                    Text("关联候选改名（\(renameRef)）：若将对应列裁决为改名且索引仅列名变化，引擎将自动抑制冗余的删建索引。")
                        .font(.system(size: 11.5))
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
            }

            HStack(alignment: .top, spacing: SemanticTokens.spacingMD) {
                SchemaCompareDefinitionBox(
                    title: "期望结构（源端定义）",
                    definition: item.desiredSummary ?? "（期望端不存在此对象）",
                    accentSurface: SemanticTokens.diffAddedSurface
                )
                SchemaCompareDefinitionBox(
                    title: "目标端当前定义（准备修改）",
                    definition: item.targetSummary ?? "（目标端当前不存在此对象）",
                    accentSurface: SemanticTokens.diffRemovedSurface
                )
            }
        }
        .padding(12)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .stroke(SemanticTokens.borderSubtle, lineWidth: 1)
        )
    }

    private func riskCallout(reason: String) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "exclamationmark.shield.fill")
                .foregroundStyle(item.riskLevel == .high ? SemanticTokens.dangerAccent : SemanticTokens.warningAccent)
            Text(reason)
                .font(.system(size: 12))
                .foregroundStyle(SemanticTokens.primaryText)
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            item.riskLevel == .high ? SemanticTokens.bannerDangerSurface : SemanticTokens.bannerWarningSurface,
            in: RoundedRectangle(cornerRadius: 6)
        )
    }
}

private struct SchemaCompareRenameCardView: View {
    let candidate: AppRenameCandidate
    @Bindable var viewModel: SchemaCompareViewModel

    var body: some View {
        let current = viewModel.renameDecisions[candidate.candidateId] ?? .unresolved
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            headerSection
            HStack(alignment: .top, spacing: SemanticTokens.spacingMD) {
                SchemaCompareDefinitionBox(
                    title: "目标端旧列（\(candidate.oldColumnName)）",
                    definition: candidate.oldColumnSummary,
                    accentSurface: SemanticTokens.diffRemovedSurface
                )
                SchemaCompareDefinitionBox(
                    title: "期望端新列（\(candidate.newColumnName)）",
                    definition: candidate.newColumnSummary,
                    accentSurface: SemanticTokens.diffAddedSurface
                )
            }
            impactNotes
            decisionButtons(current: current)
            if current == .separateDropAndAdd {
                separateCheckboxes
            }
        }
        .padding(14)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .stroke(SemanticTokens.bannerWarningBorder, lineWidth: 1)
        )
        .accessibilityIdentifier("schemaCompare.renameAdjudicationCard")
    }

    private var headerSection: some View {
        HStack {
            Image(systemName: "arrow.left.arrow.right.circle.fill")
                .font(.title3)
                .foregroundStyle(SemanticTokens.warningAccent)
            VStack(alignment: .leading, spacing: 2) {
                Text("候选改名人工裁决 · \(candidate.tableKey)")
                    .font(.headline)
                Text(
                    "目标端旧列 `\(candidate.oldColumnName)` 与期望端新列 `\(candidate.newColumnName)` "
                        + "（兼容评分 \(candidate.compatibilityScore)）默认不纳入计划，请人工二选一裁决。"
                )
                .font(.caption)
                .foregroundStyle(SemanticTokens.secondaryText)
            }
        }
    }

    @ViewBuilder
    private var impactNotes: some View {
        if candidate.alsoAltersDefinition || !candidate.affectedIndexNames.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                if candidate.alsoAltersDefinition {
                    Text("• 除改名外列定义亦存在差异，选择“按改名处理”将在 RENAME 后紧跟 ALTER/MODIFY COLUMN。")
                        .font(.caption)
                }
                if !candidate.affectedIndexNames.isEmpty {
                    Text("• 关联索引：\(candidate.affectedIndexNames.joined(separator: ", "))（改名模式自动抑制冗余删建）。")
                        .font(.caption)
                }
            }
            .foregroundStyle(SemanticTokens.secondaryText)
        }
    }

    private func decisionButtons(current: AppRenameDecision) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            decisionOptionButton(
                title: "按改名处理 (RENAME COLUMN)",
                subtitle: "保留原列数据，重命名列",
                isSelected: current == .renameColumn,
                action: { viewModel.setRenameDecision(candidate: candidate, decision: .renameColumn) }
            )
            decisionOptionButton(
                title: "拆分为独立增列 + 删列",
                subtitle: "默认仅勾新增列，删列需另行勾选",
                isSelected: current == .separateDropAndAdd,
                action: { viewModel.setRenameDecision(candidate: candidate, decision: .separateDropAndAdd) }
            )
            decisionOptionButton(
                title: "暂不处理（未裁决）",
                subtitle: "不写入 SQL，记入未处理清单",
                isSelected: current == .unresolved,
                action: { viewModel.setRenameDecision(candidate: candidate, decision: .unresolved) }
            )
        }
    }

    private var separateCheckboxes: some View {
        HStack(spacing: SemanticTokens.spacingLG) {
            Toggle(
                isOn: Binding(
                    get: { viewModel.selectedItemIds.contains(candidate.separateAddDiffItemId) },
                    set: { _ in viewModel.toggleDiffItemSelection(candidate.separateAddDiffItemId) }
                )
            ) {
                Text("勾选：新增列 `\(candidate.newColumnName)`")
                    .font(.system(size: 12, design: .monospaced))
            }
            .toggleStyle(.checkbox)

            Toggle(
                isOn: Binding(
                    get: { viewModel.selectedItemIds.contains(candidate.separateDropDiffItemId) },
                    set: { _ in viewModel.toggleDiffItemSelection(candidate.separateDropDiffItemId) }
                )
            ) {
                Text("勾选（高风险）：删除旧列 `\(candidate.oldColumnName)`")
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(SemanticTokens.dangerAccent)
            }
            .toggleStyle(.checkbox)
        }
        .padding(.top, 4)
    }

    private func decisionOptionButton(
        title: String,
        subtitle: String,
        isSelected: Bool,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 5) {
                    Image(systemName: isSelected ? "largecircle.fill.circle" : "circle")
                        .foregroundStyle(isSelected ? SemanticTokens.interactiveAccent : SemanticTokens.secondaryText)
                    Text(title)
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(SemanticTokens.primaryText)
                }
                Text(subtitle)
                    .font(.system(size: 10.5))
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
            .padding(9)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                isSelected ? SemanticTokens.selectionTintFill : SemanticTokens.controlSurface,
                in: RoundedRectangle(cornerRadius: 7)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 7)
                    .stroke(isSelected ? SemanticTokens.selectionTintBorder : SemanticTokens.borderSubtle, lineWidth: 1)
            )
        }
        .buttonStyle(.plain)
    }
}

private struct SchemaCompareDefinitionBox: View {
    let title: String
    let definition: String
    let accentSurface: Color

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(SemanticTokens.secondaryText)
            Text(definition)
                .font(.system(size: 12, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(8)
                .background(accentSurface, in: RoundedRectangle(cornerRadius: 6))
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
