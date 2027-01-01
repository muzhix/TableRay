import SwiftUI

/// Right-top inspection pane: dual-endpoint structured definition Diff for normal items,
/// or explicit 3-way human adjudication card for `RenameCandidate` (`plan-m5.md §3.5.2`).
/// Maintains strict window-wide spatial consistency: LEFT is ALWAYS Desired (Source),
/// RIGHT is ALWAYS Target (To Be Modified).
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
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.75)
        )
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
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.75)
        )
    }

    private var placeholderHint: some View {
        Text("在左侧差异树选择任意表差异或候选改名项以审查双端结构对照（支持 ↑ / ↓ 切换、Space 勾选）。")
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
        let desiredAbsent = item.desiredSummary == nil || item.category == .deletion
        let targetAbsent = item.targetSummary == nil || item.category == .addition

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
                AppInlineCallout(
                    reason,
                    systemImage: "exclamationmark.shield.fill",
                    color: item.riskLevel == .high ? SemanticTokens.dangerAccent : SemanticTokens.warningAccent
                )
            }

            if let renameRef = item.affectedByRenameCandidateId {
                AppInlineCallout(
                    "关联候选改名（\(renameRef)）：若将对应列裁决为改名且索引仅列名变化，引擎将自动抑制冗余的删建索引。",
                    systemImage: "info.circle.fill",
                    color: SemanticTokens.interactiveAccent
                )
            }

            // Strictly align with top direction bar: LEFT = Desired (Source), RIGHT = Target (To Be Modified).
            HStack(alignment: .top, spacing: SemanticTokens.spacingMD) {
                SchemaCompareDefinitionBox(
                    title: "期望结构（源端定义）",
                    definition: item.desiredSummary ?? "（期望端不存在此对象）",
                    isAbsentPlaceholder: desiredAbsent,
                    accentSurface: desiredAbsent
                        ? SemanticTokens.subtleSurface
                        : (item.category == .addition
                            ? SemanticTokens.diffAddedSurface
                            : SemanticTokens.diffModifiedSurface)
                )
                SchemaCompareDefinitionBox(
                    title: "准备修改（目标端当前定义）",
                    definition: item.targetSummary ?? "（目标端当前不存在此对象）",
                    isAbsentPlaceholder: targetAbsent,
                    accentSurface: targetAbsent
                        ? SemanticTokens.subtleSurface
                        : (item.category == .deletion
                            ? SemanticTokens.diffRemovedSurface
                            : SemanticTokens.diffModifiedSurface)
                )
            }
        }
        .padding(12)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.75)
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
            // Strictly align LEFT = Desired (Source new column), RIGHT = Target (Current old column to modify).
            HStack(alignment: .top, spacing: SemanticTokens.spacingMD) {
                SchemaCompareDefinitionBox(
                    title: "期望结构 · 源端新列（\(candidate.newColumnName)）",
                    definition: candidate.newColumnSummary,
                    isAbsentPlaceholder: false,
                    accentSurface: SemanticTokens.diffAddedSurface
                )
                SchemaCompareDefinitionBox(
                    title: "准备修改 · 目标端旧列（\(candidate.oldColumnName)）",
                    definition: candidate.oldColumnSummary,
                    isAbsentPlaceholder: false,
                    accentSurface: SemanticTokens.diffRemovedSurface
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
                .strokeBorder(SemanticTokens.bannerWarningBorder, lineWidth: 1)
        )
        .accessibilityIdentifier("schemaCompare.renameAdjudicationCard")
    }

    private var headerSection: some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: "arrow.left.arrow.right.circle.fill")
                .font(.title3)
                .foregroundStyle(SemanticTokens.warningAccent)
            VStack(alignment: .leading, spacing: 2) {
                Text("候选改名人工裁决 · \(candidate.tableKey)")
                    .font(.headline)
                Text(
                    "目标端旧列 \(candidate.oldColumnName) 与期望端新列 \(candidate.newColumnName)"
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
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .top, spacing: SemanticTokens.spacingSM) {
                decisionOptionsContent(current: current)
            }
            VStack(alignment: .leading, spacing: 6) {
                decisionOptionsContent(current: current)
            }
        }
    }

    @ViewBuilder
    private func decisionOptionsContent(current: AppRenameDecision) -> some View {
        decisionOptionButton(
            title: "按改名处理 (RENAME COLUMN)",
            subtitle: "保留目标端原列数据并重命名",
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

    private var separateCheckboxes: some View {
        HStack(spacing: SemanticTokens.spacingLG) {
            Toggle(
                isOn: Binding(
                    get: { viewModel.selectedItemIds.contains(candidate.separateAddDiffItemId) },
                    set: { _ in viewModel.toggleDiffItemSelection(candidate.separateAddDiffItemId) }
                )
            ) {
                Text("勾选：新增列 \(candidate.newColumnName)")
                    .font(.system(size: 12, design: .monospaced))
            }
            .toggleStyle(.checkbox)

            Toggle(
                isOn: Binding(
                    get: { viewModel.selectedItemIds.contains(candidate.separateDropDiffItemId) },
                    set: { _ in viewModel.toggleDiffItemSelection(candidate.separateDropDiffItemId) }
                )
            ) {
                Text("勾选（高风险）：删除目标端旧列 \(candidate.oldColumnName)")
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
                        .fixedSize(horizontal: false, vertical: true)
                }
                Text(subtitle)
                    .font(.system(size: 10.5))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(9)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                isSelected ? SemanticTokens.selectionTintFill : SemanticTokens.controlSurface,
                in: RoundedRectangle(cornerRadius: 7)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 7)
                    .strokeBorder(
                        isSelected ? SemanticTokens.selectionTintBorder : SemanticTokens.borderSubtle,
                        lineWidth: 1
                    )
            )
        }
        .buttonStyle(.plain)
    }
}

private struct SchemaCompareDefinitionBox: View {
    let title: String
    let definition: String
    let isAbsentPlaceholder: Bool
    let accentSurface: Color

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(SemanticTokens.secondaryText)
            Text(definition)
                .font(.system(size: 12, design: .monospaced))
                .foregroundStyle(isAbsentPlaceholder ? SemanticTokens.tertiaryText : SemanticTokens.primaryText)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(8)
                .background(accentSurface, in: RoundedRectangle(cornerRadius: 6))
                .overlay(
                    RoundedRectangle(cornerRadius: 6)
                        .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.5)
                )
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
