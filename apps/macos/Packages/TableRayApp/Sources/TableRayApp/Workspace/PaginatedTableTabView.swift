import SwiftUI

/// Paginated table view supporting parameterized filters, stable-key sorting, `UnstableNoPrimaryKey` warning,
/// and lossless cell copy (`T01`).
public struct PaginatedTableTabView: View {
    @Bindable public var controller: ConnectedWorkspaceController
    public let tabId: String

    @State private var filterColumn = ""
    @State private var filterOperator: AppFilterOperator = .equal
    @State private var filterText = ""
    @State private var sortColumn = ""
    @State private var sortAscending = true
    @State private var focusToken: UInt64 = 0

    public init(controller: ConnectedWorkspaceController, tabId: String) {
        self.controller = controller
        self.tabId = tabId
    }

    private var tabState: TableTabDocumentState? {
        guard let item = controller.tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item
        else { return nil }
        return state
    }

    public var body: some View {
        if let state = tabState {
            VStack(spacing: 0) {
                filterAndSortBar(state: state)
                if case let .unstableNoPrimaryKey(notice) = state.stability {
                    HStack(spacing: SemanticTokens.spacingXS) {
                        Image(systemName: "info.circle.fill")
                            .foregroundStyle(SemanticTokens.warningAccent)
                        Text(notice)
                            .font(.caption)
                        Spacer()
                    }
                    .padding(.horizontal, SemanticTokens.spacingMD)
                    .padding(.vertical, 5)
                    .background(SemanticTokens.controlBackground)
                }
                Divider()
                gridBody(state: state)
                Divider()
                paginationFooter(state: state)
            }
        }
    }

    private func filterAndSortBar(state: TableTabDocumentState) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            filterControls(state: state)
            Spacer()
            sortAndCopyControls(state: state)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
    }

    @ViewBuilder
    private func filterControls(state: TableTabDocumentState) -> some View {
        Picker("筛选列", selection: $filterColumn) {
            Text("全部列").tag("")
            ForEach(state.columns) { col in
                Text(col.name).tag(col.name)
            }
        }
        .frame(width: 140)
        .controlSize(.small)

        Picker("条件", selection: $filterOperator) {
            ForEach(AppFilterOperator.allCases) { opItem in
                Text(opItem.rawValue).tag(opItem)
            }
        }
        .frame(width: 96)
        .controlSize(.small)

        if filterOperator.requiresValue {
            TextField("参数化筛选值", text: $filterText)
                .textFieldStyle(.roundedBorder)
                .controlSize(.small)
                .frame(maxWidth: 200)
        }

        Button("应用筛选") { applyFilterAndSort() }
            .controlSize(.small)

        if !state.filters.isEmpty || !state.sorts.isEmpty {
            Button("重置") {
                filterColumn = ""
                filterText = ""
                sortColumn = ""
                controller.tabRegistry.updateTableTab(id: tabId) {
                    $0.filters = []
                    $0.sorts = []
                    $0.pageOffset = 0
                }
                Task { await controller.reloadTableTab(id: tabId) }
            }
            .controlSize(.small)
        }
    }

    @ViewBuilder
    private func sortAndCopyControls(state: TableTabDocumentState) -> some View {
        Picker("排序", selection: $sortColumn) {
            Text("默认主键序").tag("")
            ForEach(state.columns) { col in
                Text(col.name).tag(col.name)
            }
        }
        .frame(width: 130)
        .controlSize(.small)
        .onChange(of: sortColumn) { _, _ in applyFilterAndSort() }

        Button {
            sortAscending.toggle()
            applyFilterAndSort()
        } label: {
            Image(systemName: sortAscending ? "arrow.up" : "arrow.down")
        }
        .controlSize(.small)
        .help(sortAscending ? "升序" : "降序")

        Button {
            Task { await controller.copySelectedCellLosslessly(tabId: tabId) }
        } label: {
            Label("精确复制", systemImage: "doc.on.doc")
        }
        .controlSize(.small)
        .disabled(state.selectedRowIndex == nil)
    }

    @ViewBuilder
    private func gridBody(state: TableTabDocumentState) -> some View {
        switch state.displayState {
        case .empty, .permissionDenied, .disconnected:
            StateBannerView(state: state.displayState) {
                Task { await controller.reloadTableTab(id: tabId) }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .normal, .loadingRetainingPrevious, .truncated:
            VStack(spacing: 0) {
                if case .loadingRetainingPrevious = state.displayState {
                    StateBannerView(state: state.displayState) {}
                }
                GridTableViewRepresentable(
                    columns: state.columns,
                    rows: state.rows,
                    selectedRowIndex: state.selectedRowIndex,
                    focusRestoreToken: focusToken,
                    onSelectCell: { row, col in
                        controller.tabRegistry.updateTableTab(id: tabId) {
                            $0.selectedRowIndex = row
                            $0.selectedColumnIndex = col
                        }
                    },
                    onSpacePressed: { controller.isInspectorOpen.toggle() },
                    onEscapePressed: {
                        if controller.isInspectorOpen {
                            controller.isInspectorOpen = false
                            focusToken &+= 1
                        }
                    }
                )
            }
        }
    }

    private func paginationFooter(state: TableTabDocumentState) -> some View {
        HStack(spacing: SemanticTokens.spacingMD) {
            Text("本页 \(state.rows.count) 行 · 偏移 \(state.pageOffset)")
                .font(.caption.monospacedDigit())
            if !state.pkColumns.isEmpty {
                Text("稳定主键：\(state.pkColumns.joined(separator: ", "))")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
            Text("时区：\(state.sessionTz)")
                .font(.caption.monospaced())
                .foregroundStyle(SemanticTokens.secondaryText)
            Spacer()
            Button("上一页") {
                controller.tabRegistry.updateTableTab(id: tabId) {
                    $0.pageOffset = $0.pageOffset >= UInt64($0.pageSize) ? $0.pageOffset - UInt64($0.pageSize) : 0
                }
                Task { await controller.reloadTableTab(id: tabId) }
            }
            .controlSize(.small)
            .disabled(!state.hasPrev)

            Button("下一页") {
                controller.tabRegistry.updateTableTab(id: tabId) {
                    $0.pageOffset += UInt64($0.pageSize)
                }
                Task { await controller.reloadTableTab(id: tabId) }
            }
            .controlSize(.small)
            .disabled(!state.hasNext)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 5)
    }

    private func applyFilterAndSort() {
        var filters: [AppFilterCondition] = []
        if !filterColumn.isEmpty {
            let value: AppTypedValue? = if !filterOperator.requiresValue {
                nil
            } else if let intVal = Int64(filterText) {
                .int64(intVal)
            } else {
                .text(filterText)
            }
            filters.append(AppFilterCondition(columnName: filterColumn, filterOp: filterOperator, value: value))
        }
        var sorts: [AppSortSpec] = []
        if !sortColumn.isEmpty {
            sorts.append(AppSortSpec(columnName: sortColumn, ascending: sortAscending))
        }
        controller.tabRegistry.updateTableTab(id: tabId) {
            $0.filters = filters
            $0.sorts = sorts
            $0.pageOffset = 0
        }
        Task { await controller.reloadTableTab(id: tabId) }
    }
}
