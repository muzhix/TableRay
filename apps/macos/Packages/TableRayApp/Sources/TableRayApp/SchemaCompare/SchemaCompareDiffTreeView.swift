import SwiftUI

/// Left pane diff tree (`plan-m5.md §3.5.2`):
/// 1. Pinned "候选改名（需人工裁决，默认不选）" section;
/// 2. Table-grouped diff tree with tri-modal symbols, risk badges, and safe parent checkboxes
///    (Low-risk non-deletions only);
/// 3. Fixed bottom summary cards for uncovered objects and permission gaps.
public struct SchemaCompareDiffTreeView: View {
    @Bindable public var viewModel: SchemaCompareViewModel
    public let onSelectItemInCompactMode: (() -> Void)?

    public init(
        viewModel: SchemaCompareViewModel,
        onSelectItemInCompactMode: (() -> Void)? = nil
    ) {
        self.viewModel = viewModel
        self.onSelectItemInCompactMode = onSelectItemInCompactMode
    }

    public var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    if let diff = viewModel.diff {
                        renameSection(candidates: filteredRenames(in: diff))
                        tableGroupsSection(diff: diff)
                    }
                }
                .padding(10)
            }
            Divider()
            bottomUncoveredSummary
        }
        .background(SemanticTokens.sidebarBackground)
        .accessibilityIdentifier("schemaCompare.diffTree")
    }

    @ViewBuilder
    private func renameSection(candidates: [AppRenameCandidate]) -> some View {
        if !candidates.isEmpty && (viewModel.filterKind == .all || viewModel.filterKind == .rename) {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 6) {
                    Image(systemName: "arrow.left.arrow.right.circle.fill")
                        .font(.system(size: 12))
                        .foregroundStyle(SemanticTokens.warningAccent)
                    Text("候选改名（需人工裁决，默认不选）")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(SemanticTokens.primaryText)
                    Spacer()
                    Text("\(candidates.count)")
                        .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                        .padding(.horizontal, 6)
                        .padding(.vertical, 1)
                        .background(SemanticTokens.diffRenameSurface, in: Capsule())
                        .foregroundStyle(SemanticTokens.warningAccent)
                }

                ForEach(candidates) { cand in
                    renameRow(cand)
                }
            }
            .padding(8)
            .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 8))
            .overlay(
                RoundedRectangle(cornerRadius: 8)
                    .stroke(SemanticTokens.bannerWarningBorder, lineWidth: 1)
            )
        }
    }

    private func renameRow(_ cand: AppRenameCandidate) -> some View {
        let isActive = viewModel.activeSelection == .renameCandidate(cand.candidateId)
        let decision = viewModel.renameDecisions[cand.candidateId] ?? .unresolved
        let decisionBadge: (text: String, color: Color) = switch decision {
        case .unresolved: ("待裁决", SemanticTokens.warningAccent)
        case .renameColumn: ("按改名", SemanticTokens.successAccent)
        case .separateDropAndAdd: ("拆为删+增", SemanticTokens.interactiveAccent)
        }

        return Button {
            viewModel.activeSelection = .renameCandidate(cand.candidateId)
            onSelectItemInCompactMode?()
        } label: {
            HStack(spacing: 6) {
                Text("⇄")
                    .font(.system(size: 12, weight: .bold))
                    .foregroundStyle(SemanticTokens.warningAccent)
                VStack(alignment: .leading, spacing: 2) {
                    Text("\(cand.tableName).\(cand.oldColumnName) → \(cand.newColumnName)")
                        .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                        .foregroundStyle(SemanticTokens.primaryText)
                        .lineLimit(1)
                    Text("兼容分 \(cand.compatibilityScore) · 影响索引 \(cand.affectedIndexNames.count)")
                        .font(.system(size: 10.5))
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
                Spacer()
                Text(decisionBadge.text)
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(decisionBadge.color)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(SemanticTokens.neutralChipSurface, in: Capsule())
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(
                isActive ? SemanticTokens.selectionTintFill : SemanticTokens.diffRenameSurface,
                in: RoundedRectangle(cornerRadius: 6)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 6)
                    .stroke(isActive ? SemanticTokens.selectionTintBorder : .clear, lineWidth: 1)
            )
        }
        .buttonStyle(.plain)
        .accessibilityLabel(
            "候选改名 \(cand.tableName) 表 \(cand.oldColumnName) 改为 \(cand.newColumnName)，状态 \(decisionBadge.text)"
        )
    }

    @ViewBuilder
    private func tableGroupsSection(diff: AppSchemaDiff) -> some View {
        let groups = groupedFilteredItems(in: diff)
        if groups.isEmpty && viewModel.filterKind != .rename && viewModel.filterKind != .uncovered {
            VStack(spacing: 6) {
                Image(systemName: "checkmark.seal")
                    .font(.title3)
                    .foregroundStyle(SemanticTokens.successAccent)
                Text("当前筛选条件下无结构差异")
                    .font(.callout)
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 28)
        } else {
            ForEach(groups, id: \.tableKey) { group in
                SchemaCompareTableGroupCard(
                    tableKey: group.tableKey,
                    items: group.items,
                    viewModel: viewModel,
                    onSelectItemInCompactMode: onSelectItemInCompactMode
                )
            }
        }
    }

    private var bottomUncoveredSummary: some View {
        let uncoveredCount = viewModel.diff?.unsupportedOrUncovered.count ?? 0
        let gapCount = viewModel.diff?.permissionGaps.count ?? 0
        let uncoveredColor = uncoveredCount > 0 ? SemanticTokens.warningAccent : SemanticTokens.tertiaryText
        let gapColor = gapCount > 0 ? SemanticTokens.dangerAccent : SemanticTokens.tertiaryText

        return HStack(spacing: 8) {
            Button {
                viewModel.activeSelection = .uncoveredSummary
                viewModel.bottomTab = .unhandled
                onSelectItemInCompactMode?()
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "exclamationmark.triangle")
                        .font(.system(size: 11))
                        .foregroundStyle(uncoveredColor)
                    Text("未覆盖项 (\(uncoveredCount))")
                        .font(.system(size: 11.5, weight: .medium))
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(SemanticTokens.diffUncoveredSurface, in: RoundedRectangle(cornerRadius: 6))
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("schemaCompare.uncoveredSummaryButton")

            Button {
                viewModel.activeSelection = .permissionGapsSummary
                viewModel.bottomTab = .unhandled
                onSelectItemInCompactMode?()
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "lock.shield")
                        .font(.system(size: 11))
                        .foregroundStyle(gapColor)
                    Text("权限缺口 (\(gapCount))")
                        .font(.system(size: 11.5, weight: .medium))
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(SemanticTokens.diffUncoveredSurface, in: RoundedRectangle(cornerRadius: 6))
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("schemaCompare.permissionGapsButton")

            Spacer()
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(SemanticTokens.chromeBarBackground)
    }
}

private extension SchemaCompareDiffTreeView {
    func filteredRenames(in diff: AppSchemaDiff) -> [AppRenameCandidate] {
        let query = viewModel.searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !query.isEmpty else { return diff.renameCandidates }
        return diff.renameCandidates.filter { cand in
            cand.tableKey.lowercased().contains(query)
                || cand.oldColumnName.lowercased().contains(query)
                || cand.newColumnName.lowercased().contains(query)
        }
    }

    func itemMatchesFilter(_ item: AppSchemaDiffItem, query: String) -> Bool {
        if viewModel.hideMetadataOnly && item.isMetadataOnly { return false }
        let categoryAllowed: Bool = switch viewModel.filterKind {
        case .all: true
        case .addition: item.category == .addition
        case .modification: item.category == .modification
        case .deletion: item.category == .deletion
        case .rename, .uncovered: false
        }
        guard categoryAllowed else { return false }
        guard !query.isEmpty else { return true }
        return item.tableKey.lowercased().contains(query)
            || item.objectName.lowercased().contains(query)
            || item.summary.lowercased().contains(query)
    }

    func groupedFilteredItems(in diff: AppSchemaDiff) -> [(tableKey: String, items: [AppSchemaDiffItem])] {
        let query = viewModel.searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        var grouped: [String: [AppSchemaDiffItem]] = [:]
        var order: [String] = []
        for item in diff.allItems where itemMatchesFilter(item, query: query) {
            if grouped[item.tableKey] == nil {
                order.append(item.tableKey)
            }
            grouped[item.tableKey, default: []].append(item)
        }
        return order.map { key in (tableKey: key, items: grouped[key] ?? []) }
    }
}

private struct SchemaCompareTableGroupCard: View {
    let tableKey: String
    let items: [AppSchemaDiffItem]
    @Bindable var viewModel: SchemaCompareViewModel
    let onSelectItemInCompactMode: (() -> Void)?

    var body: some View {
        let lowRiskEligible = items.filter { $0.riskLevel == .low && $0.category != .deletion }
        let allLowSelected = !lowRiskEligible.isEmpty
            && lowRiskEligible.allSatisfy { viewModel.selectedItemIds.contains($0.diffItemId) }

        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                if !lowRiskEligible.isEmpty {
                    Button {
                        viewModel.toggleTableLowRiskItems(tableKey: tableKey)
                    } label: {
                        Image(systemName: allLowSelected ? "checkmark.square.fill" : "square")
                            .font(.system(size: 13))
                            .foregroundStyle(
                                allLowSelected ? SemanticTokens.interactiveAccent : SemanticTokens.secondaryText
                            )
                    }
                    .buttonStyle(.plain)
                    .help("仅切换此表低风险非删除项（绝不自动勾选删除或改名项）")
                    .accessibilityLabel("切换表 \(tableKey) 的低风险新增项")
                }
                Image(systemName: "tablecells")
                    .font(.system(size: 11))
                    .foregroundStyle(SemanticTokens.secondaryText)
                Text(tableKey)
                    .font(.system(size: 12, weight: .semibold, design: .monospaced))
                    .foregroundStyle(SemanticTokens.primaryText)
                Spacer()
                Text("\(items.count) 项")
                    .font(.system(size: 10.5, design: .monospaced))
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
            .padding(.horizontal, 6)
            .padding(.top, 4)

            ForEach(items) { item in
                SchemaCompareDiffItemRow(
                    item: item,
                    isSelected: viewModel.selectedItemIds.contains(item.diffItemId),
                    isActive: viewModel.activeSelection == .diffItem(item.diffItemId),
                    onToggleCheck: { viewModel.toggleDiffItemSelection(item.diffItemId) },
                    onFocus: {
                        viewModel.activeSelection = .diffItem(item.diffItemId)
                        onSelectItemInCompactMode?()
                    }
                )
            }
        }
        .padding(6)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .stroke(SemanticTokens.borderSubtle, lineWidth: 1)
        )
    }
}
