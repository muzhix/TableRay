import SwiftUI

/// Modal sheet to configure desired (source) & target endpoints, database/schema dropdowns,
/// and progressive whole-DB vs single-table compare scope.
/// Built on `AppModalSheetScaffold` + `AppFormGroupCard` + `AppInlineCallout` for strict visual consistency.
public struct SchemaCompareEndpointSheet: View {
    @Bindable public var viewModel: SchemaCompareViewModel
    @Environment(\.dismiss) private var dismiss

    @State private var scopeMode: EndpointScopeMode = .wholeScope
    @State private var selectedTableChoice = ""
    @State private var tableSearchQuery = ""
    @State private var useManualTableInput = false

    private enum EndpointScopeMode: String, CaseIterable, Identifiable {
        case wholeScope = "整库 / Schema"
        case singleTable = "指定单表"
        var id: String { rawValue }
    }

    public init(viewModel: SchemaCompareViewModel) {
        self.viewModel = viewModel
    }

    public var body: some View {
        AppModalSheetScaffold(
            title: "配置跨环境结构比较双端",
            subtitle: "左侧为期望结构（源端），右侧为准备修改（目标端）· 1.0 仅只读采集并导出迁移 SQL",
            systemImage: "arrow.left.arrow.right.square",
            content: {
                endpointPairRow
                compareScopeCard
                validationCallouts
            },
            footerLeading: {
                HStack(spacing: 5) {
                    Image(systemName: "shield.lefthalf.filled")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.secondaryText)
                    Text(footerHintText)
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .lineLimit(1)
                }
            },
            footerTrailing: {
                Button("取消", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button {
                    applySelectionAndStart()
                } label: {
                    Label("采集快照并开始比较", systemImage: "arrow.triangle.2.circlepath")
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
                .disabled(!canStartCompare)
            }
        )
        .frame(width: 720, height: preferredSheetHeight)
        .onAppear {
            let existing = (viewModel.focusedTableName ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if existing.isEmpty {
                scopeMode = .wholeScope
                selectedTableChoice = ""
            } else {
                scopeMode = .singleTable
                selectedTableChoice = existing
            }
            Task {
                await viewModel.refreshEndpointDiscovery(isTarget: false, forceNetwork: false)
                await viewModel.refreshEndpointDiscovery(isTarget: true, forceNetwork: false)
            }
        }
    }
}

private extension SchemaCompareEndpointSheet {
    var preferredSheetHeight: CGFloat {
        let isPg = viewModel.desiredProfile?.engineKind == .postgres
            || viewModel.targetProfile?.engineKind == .postgres
        var height: CGFloat = isPg ? 460 : 410
        if scopeMode == .singleTable { height += 68 }
        if mismatchedDialectProfiles != nil || viewModel.isSameEndpointPair { height += 48 }
        return min(620, height)
    }

    var endpointPairRow: some View {
        HStack(alignment: .top, spacing: SemanticTokens.spacingSM) {
            SchemaCompareEndpointFormCard(
                title: "期望结构（源端）",
                roleSubtitle: "作为基准模板，不会被修改",
                isTarget: false,
                peerDialect: nil,
                viewModel: viewModel
            )

            VStack(spacing: 6) {
                Spacer(minLength: 0)
                Image(systemName: "arrow.right")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(SemanticTokens.secondaryText)
                Button {
                    viewModel.swapEndpointSheetConfiguration()
                } label: {
                    Image(systemName: "arrow.left.arrow.right")
                        .font(.system(size: 11, weight: .semibold))
                        .frame(width: 24, height: 22)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .help("互换期望端（源端）与准备修改（目标端）")
                .accessibilityLabel("互换源端与目标端")
                Spacer(minLength: 0)
            }
            .frame(width: 34)

            SchemaCompareEndpointFormCard(
                title: "准备修改（目标端）",
                roleSubtitle: "将针对此端生成迁移 SQL",
                isTarget: true,
                peerDialect: viewModel.desiredProfile?.engineKind,
                viewModel: viewModel
            )
        }
    }

    var compareScopeCard: some View {
        AppFormGroupCard(
            title: "比较范围",
            subtitle: scopeMode == .wholeScope ? "整库或选定 Schema 批量对比" : "单表秒级直达，比较后可一键展开整库",
            trailing: {
                Picker("比较范围", selection: $scopeMode) {
                    ForEach(EndpointScopeMode.allCases) { mode in
                        Text(mode.rawValue).tag(mode)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 210)
            },
            content: {
                if scopeMode == .wholeScope {
                    HStack(spacing: 6) {
                        Image(systemName: "square.stack.3d.up")
                            .font(.system(size: 11.5))
                            .foregroundStyle(SemanticTokens.secondaryText)
                        Text("将使用固定 7–8 条批量目录查询，一次性比较所选库 / Schema 下的全部普通表与索引。")
                            .font(.system(size: 11.5))
                            .foregroundStyle(SemanticTokens.secondaryText)
                    }
                } else {
                    singleTablePickerContent
                }
            }
        )
    }

    @ViewBuilder
    var singleTablePickerContent: some View {
        let choices = filteredTableChoices
        let isLoadingTables = viewModel.desiredDiscovery.isLoadingTables
            || viewModel.targetDiscovery.isLoadingTables
        let hasDropdownChoices = !viewModel.mergedTableChoices.isEmpty && !useManualTableInput

        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                if hasDropdownChoices {
                    SchemaCompareFullWidthMenuPicker(
                        title: selectedTableChoice.isEmpty ? "从已发现的表中选择…" : selectedTableChoice,
                        isPlaceholder: selectedTableChoice.isEmpty,
                        isMonospaced: !selectedTableChoice.isEmpty
                    ) {
                        ForEach(choices) { choice in
                            Button {
                                applyTableChoice(choice)
                            } label: {
                                let isCurrent = choice.tableName == selectedTableChoice
                                    || choice.displayName == selectedTableChoice
                                HStack {
                                    Text("\(choice.displayName)（\(choice.presenceLabel)）")
                                    if isCurrent {
                                        Image(systemName: "checkmark")
                                    }
                                }
                            }
                        }
                    }
                    .accessibilityLabel("选择单表")
                } else {
                    TextField("输入单表名（如 orders）", text: $selectedTableChoice)
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 12, design: .monospaced))
                }

                if isLoadingTables {
                    ProgressView().controlSize(.small)
                }

                if !viewModel.mergedTableChoices.isEmpty {
                    Button(useManualTableInput ? "下拉选择" : "手动输入") {
                        useManualTableInput.toggle()
                    }
                    .controlSize(.small)
                }
            }

            if hasDropdownChoices, viewModel.mergedTableChoices.count > 12 {
                tableFilterSearchRow(filteredCount: choices.count)
            }
        }
    }

    func tableFilterSearchRow(filteredCount: Int) -> some View {
        let placeholder = "快速过滤表清单…（当前 \(filteredCount)/\(viewModel.mergedTableChoices.count) 张）"
        return HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.tertiaryText)
            TextField(placeholder, text: $tableSearchQuery)
                .textFieldStyle(.plain)
                .font(.system(size: 11.5))
            if !tableSearchQuery.isEmpty {
                Button {
                    tableSearchQuery = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                }
                .buttonStyle(.plain)
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 6))
        .overlay(
            RoundedRectangle(cornerRadius: 6)
                .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.75)
        )
    }

    @ViewBuilder
    var validationCallouts: some View {
        if let pair = mismatchedDialectProfiles {
            AppInlineCallout(
                "所选两端引擎不同（\(pair.0.engineKind.rawValue) vs \(pair.1.engineKind.rawValue)），1.0 仅支持同引擎同主次版本比较。",
                systemImage: "exclamationmark.triangle.fill",
                color: SemanticTokens.dangerAccent
            )
        } else if viewModel.isSameEndpointPair {
            AppInlineCallout(
                "源端与目标端指向同一连接与同一库/Schema，比较结果将无任何差异。请切换其中一端。",
                systemImage: "info.circle.fill",
                color: SemanticTokens.warningAccent
            )
        }
    }

    var filteredTableChoices: [SchemaCompareTableChoice] {
        let query = tableSearchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !query.isEmpty else { return viewModel.mergedTableChoices }
        return viewModel.mergedTableChoices.filter {
            $0.displayName.lowercased().contains(query) || $0.tableName.lowercased().contains(query)
        }
    }

    func applyTableChoice(_ choice: SchemaCompareTableChoice) {
        selectedTableChoice = choice.tableName
        guard viewModel.desiredProfile?.engineKind == .postgres,
              let schema = choice.schemaName,
              !schema.isEmpty
        else { return }
        if viewModel.desiredSchema.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            viewModel.desiredSchema = schema
        }
        if viewModel.targetSchema.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            viewModel.targetSchema = schema
        }
    }

    func applySelectionAndStart() {
        if scopeMode == .singleTable {
            let trimmed = selectedTableChoice.trimmingCharacters(in: .whitespacesAndNewlines)
            viewModel.focusedTableName = trimmed.isEmpty ? nil : trimmed
        } else {
            viewModel.focusedTableName = nil
        }
        dismiss()
        Task { await viewModel.captureAndCompare() }
    }

    var mismatchedDialectProfiles: (AppConnectionProfile, AppConnectionProfile)? {
        guard let desired = viewModel.desiredProfile,
              let target = viewModel.targetProfile,
              desired.engineKind != target.engineKind
        else { return nil }
        return (desired, target)
    }

    var canStartCompare: Bool {
        guard let desired = viewModel.desiredProfile,
              let target = viewModel.targetProfile,
              desired.engineKind == target.engineKind,
              !viewModel.isSameEndpointPair
        else { return false }
        let dDb = viewModel.desiredDatabase.trimmingCharacters(in: .whitespacesAndNewlines)
        let tDb = viewModel.targetDatabase.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !dDb.isEmpty, !tDb.isEmpty else { return false }
        if scopeMode == .singleTable {
            return !selectedTableChoice.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
        return true
    }

    var footerHintText: String {
        if viewModel.desiredProfile == nil || viewModel.targetProfile == nil {
            return "请先为源端与目标端选择同方言连接"
        }
        if mismatchedDialectProfiles != nil {
            return "两端方言不一致，无法开始比较"
        }
        if viewModel.isSameEndpointPair {
            return "源端与目标端完全相同，请修改其中一端"
        }
        let dDbEmpty = viewModel.desiredDatabase.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        let tDbEmpty = viewModel.targetDatabase.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        if dDbEmpty || tDbEmpty {
            return "请为两端选择或输入数据库名称"
        }
        let singleEmpty = selectedTableChoice.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        if scopeMode == .singleTable, singleEmpty {
            return "请选择要对比的单表名称"
        }
        return "PlanOnly · 仅生成并导出迁移 SQL，绝不跨环境直写"
    }
}
