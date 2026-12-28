import SwiftUI

/// Unified single-row bottom footer for table document tabs (`docs/workspace-ui-redesign.md §4.5.3`).
public struct TableBottomFooterView: View {
    public let state: TableTabDocumentState
    public let onSelectSubView: (TableSubViewMode) -> Void
    public let onToggleFilter: () -> Void
    public let onToggleColumnVisibility: (String, Bool) -> Void
    public let onShowAllColumns: () -> Void
    public let onPrevPage: () -> Void
    public let onNextPage: () -> Void
    public let onRefresh: () -> Void
    public let onAppendInsertRow: (() -> Void)?

    @State private var isColumnPopoverPresented = false
    @State private var columnSearchText = ""

    public init(
        state: TableTabDocumentState,
        onSelectSubView: @escaping (TableSubViewMode) -> Void,
        onToggleFilter: @escaping () -> Void,
        onToggleColumnVisibility: @escaping (String, Bool) -> Void,
        onShowAllColumns: @escaping () -> Void,
        onPrevPage: @escaping () -> Void,
        onNextPage: @escaping () -> Void,
        onRefresh: @escaping () -> Void,
        onAppendInsertRow: (() -> Void)? = nil
    ) {
        self.state = state
        self.onSelectSubView = onSelectSubView
        self.onToggleFilter = onToggleFilter
        self.onToggleColumnVisibility = onToggleColumnVisibility
        self.onShowAllColumns = onShowAllColumns
        self.onPrevPage = onPrevPage
        self.onNextPage = onNextPage
        self.onRefresh = onRefresh
        self.onAppendInsertRow = onAppendInsertRow
    }

    public var body: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            subViewSegmentedControl
            Divider().frame(height: 14)
            footerMetrics
            Spacer()
            filterAndColumnButtons
            Divider().frame(height: 14)
            paginationAndRefreshButtons
        }
        .padding(.horizontal, SemanticTokens.spacingSM)
        .frame(height: 28)
        .background(SemanticTokens.subtleSurface)
    }

    private var subViewSegmentedControl: some View {
        HStack(spacing: 2) {
            ForEach(TableSubViewMode.allCases) { mode in
                let isSelected = state.subViewMode == mode
                Button {
                    onSelectSubView(mode)
                } label: {
                    Text(mode.rawValue)
                        .font(.system(size: 11.5, weight: isSelected ? .semibold : .regular))
                        .foregroundStyle(isSelected ? Color.white : SemanticTokens.secondaryText)
                        .padding(.horizontal, 10)
                        .frame(height: 20)
                        .background(
                            isSelected ? SemanticTokens.environmentDev : Color.clear,
                            in: RoundedRectangle(cornerRadius: 4)
                        )
                }
                .buttonStyle(.plain)
            }
        }
        .padding(2)
        .background(SemanticTokens.chromeBarBackground, in: RoundedRectangle(cornerRadius: 6))
    }

    private var footerMetrics: some View {
        HStack(spacing: 10) {
            Text(
                verbatim: GridColumnLayoutHelper.paginationSummary(
                    pageOffset: state.pageOffset,
                    rowCount: state.rows.count,
                    hasNext: state.hasNext
                )
            )
            .font(SemanticTokens.footerMetricFont)
            .foregroundStyle(SemanticTokens.primaryText)

            if !state.editDraft.insertedRows.isEmpty {
                Text(verbatim: "+\(state.editDraft.insertedRows.count) 待新增")
                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                    .foregroundStyle(SemanticTokens.successAccent)
            }

            if !state.pkColumns.isEmpty {
                Text(verbatim: "主键: \(state.pkColumns.joined(separator: ", "))")
                    .font(SemanticTokens.footerLabelFont)
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(1)
            }

            Text(verbatim: state.sessionTz)
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(SemanticTokens.tertiaryText)
        }
    }

    private var filterAndColumnButtons: some View {
        HStack(spacing: 6) {
            if state.subViewMode == .data, state.editCapability?.editable == true, let onAppendInsertRow {
                Button(action: onAppendInsertRow) {
                    HStack(spacing: 3) {
                        Image(systemName: "plus")
                            .font(.system(size: 10.5, weight: .semibold))
                        Text("新增行")
                            .font(SemanticTokens.footerLabelFont)
                    }
                    .padding(.horizontal, 7)
                    .frame(height: 20)
                    .foregroundStyle(SemanticTokens.successAccent)
                    .background(
                        SemanticTokens.successAccent.opacity(0.10),
                        in: RoundedRectangle(cornerRadius: 4)
                    )
                }
                .buttonStyle(.plain)
                .help("在本地草稿中新增一行（支持 DEFAULT / NULL，审阅后再提交）")
            }

            let filterCount = state.filters.count
            Button(action: onToggleFilter) {
                HStack(spacing: 4) {
                    Image(systemName: "line.3.horizontal.decrease.circle")
                        .font(.system(size: 11))
                    Text(filterCount > 0 ? "筛选 (\(String(filterCount)))" : "筛选")
                        .font(SemanticTokens.footerLabelFont)
                }
                .padding(.horizontal, 7)
                .frame(height: 20)
                .foregroundStyle(
                    filterCount > 0 || state.isFilterBarVisible
                        ? SemanticTokens.environmentDev
                        : SemanticTokens.secondaryText
                )
                .background(
                    filterCount > 0 || state.isFilterBarVisible
                        ? SemanticTokens.environmentDev.opacity(0.12)
                        : Color.clear,
                    in: RoundedRectangle(cornerRadius: 4)
                )
            }
            .buttonStyle(.plain)
            .help("展开/收起多条件参数化筛选 (⌘F)")

            Button {
                isColumnPopoverPresented.toggle()
            } label: {
                HStack(spacing: 3) {
                    Image(systemName: "rectangle.split.3x1")
                        .font(.system(size: 11))
                    Text(state.hiddenColumns.isEmpty ? "列" : "列 (-\(String(state.hiddenColumns.count)))")
                        .font(SemanticTokens.footerLabelFont)
                }
                .padding(.horizontal, 6)
                .frame(height: 20)
                .foregroundStyle(
                    state.hiddenColumns.isEmpty ? SemanticTokens.secondaryText : SemanticTokens.environmentDev
                )
            }
            .buttonStyle(.plain)
            .popover(isPresented: $isColumnPopoverPresented, arrowEdge: .top) {
                columnVisibilityPopover
            }
            .help("选择显示或隐藏列")
        }
    }

    private var paginationAndRefreshButtons: some View {
        HStack(spacing: 4) {
            Button(action: onPrevPage) {
                Image(systemName: "chevron.left")
                    .font(.system(size: 11, weight: .semibold))
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .foregroundStyle(state.hasPrev ? SemanticTokens.primaryText : SemanticTokens.tertiaryText)
            .disabled(!state.hasPrev)
            .help("上一页")

            Button(action: onNextPage) {
                Image(systemName: "chevron.right")
                    .font(.system(size: 11, weight: .semibold))
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .foregroundStyle(state.hasNext ? SemanticTokens.primaryText : SemanticTokens.tertiaryText)
            .disabled(!state.hasNext)
            .help("下一页")

            Button(action: onRefresh) {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: 11))
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .foregroundStyle(SemanticTokens.secondaryText)
            .help("刷新当前表 (⌘R)")
        }
    }

    private var columnVisibilityPopover: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                let visibleCount = state.columns.count - state.hiddenColumns.count
                Text("显示列（\(String(visibleCount))/\(String(state.columns.count))）")
                    .font(.caption.weight(.semibold))
                Spacer()
                if !state.hiddenColumns.isEmpty {
                    Button("全部显示", action: onShowAllColumns)
                        .controlSize(.mini)
                }
            }
            TextField("过滤列名…", text: $columnSearchText)
                .textFieldStyle(.roundedBorder)
                .controlSize(.small)

            let query = columnSearchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            let matching = state.columns.filter { query.isEmpty || $0.name.lowercased().contains(query) }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 4) {
                    ForEach(matching) { col in
                        let binding = Binding<Bool>(
                            get: { !state.hiddenColumns.contains(col.name) },
                            set: { onToggleColumnVisibility(col.name, $0) }
                        )
                        Toggle(isOn: binding) {
                            Text(verbatim: col.name)
                                .font(.system(size: 11.5, design: .monospaced))
                        }
                        .toggleStyle(.checkbox)
                    }
                }
            }
            .frame(maxHeight: 240)
        }
        .padding(10)
        .frame(width: 240)
    }
}
