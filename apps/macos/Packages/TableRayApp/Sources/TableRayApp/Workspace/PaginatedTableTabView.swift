import AppKit
import SwiftUI

/// High-density paginated table document view with default-hidden multi-condition filter drawer (`⌘F`),
/// header-click sorting, row-number gutter, smart column widths, `[数据 | 结构]` sub-view switcher,
/// and unified single-row bottom footer (`docs/workspace-ui-redesign.md §4.5`).
public struct PaginatedTableTabView: View {
    @Bindable public var controller: ConnectedWorkspaceController
    public let tabId: String

    @State private var filterDraftRows: [FilterDraftRow] = [FilterDraftRow()]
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
                if state.subViewMode == .data, state.isFilterBarVisible {
                    TableFilterDrawerView(
                        columns: state.columns,
                        rows: $filterDraftRows,
                        onApply: { applyFilterDrafts() },
                        onClear: { clearFilters() },
                        onClose: { toggleFilterBar(forceOpen: false) }
                    )
                    Divider()
                }

                if state.subViewMode == .data, case let .unstableNoPrimaryKey(notice) = state.stability {
                    unstablePrimaryKeyBanner(notice: notice)
                    Divider()
                }

                if state.subViewMode == .data, let readbackFail = state.committedReadbackFailureDetail {
                    TableCommittedReadbackFailedBanner(detail: readbackFail) {
                        Task { await controller.reloadTableTab(id: tabId) }
                    }
                    Divider()
                }

                if state.subViewMode == .data, state.editDraft.hasChanges {
                    TableStagedEditDraftBanner(
                        state: state,
                        onAppendInsertRow: { appendInsertRow(state: state) },
                        onUndo: { controller.tabRegistry.updateTableTab(id: tabId) { $0.editDraft.undoLast() } },
                        onDiscardAll: { controller.tabRegistry.updateTableTab(id: tabId) { $0.editDraft.clearAll() } },
                        onOpenReview: { Task { await controller.prepareEditReview(tabId: tabId) } }
                    )
                    Divider()
                }

                switch state.subViewMode {
                case .data:
                    gridBody(state: state)
                    if !state.editDraft.insertedRows.isEmpty {
                        Divider()
                        TableStagedInsertedRowsTray(
                            state: state,
                            onEditInsertedCell: { insKey, colInfo, val in
                                controller.activeCellEdit = ActiveCellEditTarget(
                                    tabId: tabId,
                                    rowIndex: nil,
                                    insertedRowKey: insKey,
                                    columnInfo: colInfo,
                                    initialValue: val
                                )
                            },
                            onRemoveInsertedRow: { insKey in
                                controller.tabRegistry.updateTableTab(id: tabId) {
                                    $0.editDraft.removeInsertedRow(clientRowKey: insKey)
                                }
                            }
                        )
                    }
                case .structure:
                    TableStructureReadonlyView(state: state)
                }

                Divider()
                TableBottomFooterView(
                    state: state,
                    onSelectSubView: { mode in
                        controller.tabRegistry.updateTableTab(id: tabId) { $0.subViewMode = mode }
                    },
                    onToggleFilter: { toggleFilterBar(forceOpen: nil) },
                    onToggleColumnVisibility: { colName, show in
                        toggleColumnVisibility(columnName: colName, show: show)
                    },
                    onShowAllColumns: {
                        controller.tabRegistry.updateTableTab(id: tabId) { $0.hiddenColumns.removeAll() }
                    },
                    onPrevPage: { stepPage(forward: false) },
                    onNextPage: { stepPage(forward: true) },
                    onRefresh: { Task { await controller.reloadTableTab(id: tabId) } },
                    onAppendInsertRow: state.editCapability?.editable == true
                        ? { appendInsertRow(state: state) }
                        : nil
                )
            }
            .background(hiddenShortcutButtons)
            .onChange(of: tabId, initial: true) { _, _ in
                syncDraftsFromState()
            }
        }
    }

    private var hiddenShortcutButtons: some View {
        ZStack {
            Button("") { toggleFilterBar(forceOpen: nil) }
                .keyboardShortcut("f", modifiers: .command)
            Button("") { Task { await controller.prepareEditReview(tabId: tabId) } }
                .keyboardShortcut("p", modifiers: [.command, .shift])
        }
        .frame(width: 0, height: 0)
        .opacity(0)
        .accessibilityHidden(true)
    }

    private func appendInsertRow(state: TableTabDocumentState) {
        guard let cols = state.editCapability?.columns else { return }
        controller.tabRegistry.updateTableTab(id: tabId) {
            _ = $0.editDraft.appendInsertedRow(columns: cols)
        }
    }

    private func unstablePrimaryKeyBanner(notice: String) -> some View {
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
                makeGridView(state: state)
            }
        }
    }

    private func makeGridView(state: TableTabDocumentState) -> some View {
        let canEdit = state.editCapability?.editable == true
        return GridTableViewRepresentable(
            columns: state.columns,
            rows: state.rows,
            selectedRowIndex: state.selectedRowIndex,
            selectedColumnIndex: state.selectedColumnIndex,
            focusRestoreToken: focusToken,
            pageOffset: state.pageOffset,
            showRowNumbers: true,
            hiddenColumns: state.hiddenColumns,
            savedColumnWidths: state.columnWidths,
            activeSort: state.sorts.first,
            editDraft: state.editDraft,
            onSelectCell: { selectCell(row: $0, col: $1) },
            onSpacePressed: { controller.isInspectorOpen.toggle() },
            onEscapePressed: { handleEscape(state: state) },
            onColumnHeaderClick: { handleHeaderSortClick(columnName: $0, currentSorts: state.sorts) },
            onColumnWidthChanged: { colName, width in
                controller.tabRegistry.updateTableTab(id: tabId) { $0.columnWidths[colName] = width }
            },
            onCopyCell: { row, col in
                Task {
                    await controller.copySelectedCellLosslessly(
                        tabId: tabId,
                        rowOverride: row,
                        columnOverride: col
                    )
                }
            },
            onCopyRowAsJson: { copyRowAsJson(state: state, rowIndex: $0) },
            onFilterByCellValue: { applyQuickFilter(columnName: $0, value: $1) },
            onEditCell: canEdit ? { row, col in openEditor(row: row, col: col) } : nil,
            onSetNullCell: canEdit ? { setQuickSentinel(row: $0, col: $1, value: .null) } : nil,
            onSetEmptyCell: canEdit ? { setQuickSentinel(row: $0, col: $1, value: .emptyString) } : nil,
            onRevertCell: canEdit ? { revertCell(row: $0, col: $1) } : nil,
            onToggleDeleteRow: canEdit ? { toggleDeleteRow($0) } : nil,
            onPasteTsv: canEdit ? { controller.handlePasteIntoTable(tabId: tabId, tsvText: $0) } : nil,
            onUndoDraft: canEdit ? { undoDraft() } : nil
        )
    }
}

private extension PaginatedTableTabView {
    func selectCell(row: Int, col: Int) {
        controller.tabRegistry.updateTableTab(id: tabId) {
            $0.selectedRowIndex = row
            $0.selectedColumnIndex = col
        }
    }

    func openEditor(row: Int, col: Int) {
        Task { await controller.openCellEditor(tabId: tabId, rowIndex: row, columnOrdinal: col) }
    }

    func setQuickSentinel(row: Int, col: Int, value: AppTypedValue) {
        controller.setCellQuickSentinel(tabId: tabId, rowIndex: row, columnOrdinal: col, value: value)
    }

    func revertCell(row: Int, col: Int) {
        controller.tabRegistry.updateTableTab(id: tabId) {
            $0.editDraft.revertCell(rowIndex: row, columnOrdinal: col)
        }
    }

    func toggleDeleteRow(_ row: Int) {
        controller.tabRegistry.updateTableTab(id: tabId) {
            $0.editDraft.toggleDeleteRow(row)
        }
    }

    func undoDraft() {
        controller.tabRegistry.updateTableTab(id: tabId) { $0.editDraft.undoLast() }
    }

    func toggleColumnVisibility(columnName: String, show: Bool) {
        controller.tabRegistry.updateTableTab(id: tabId) { state in
            if show {
                state.hiddenColumns.remove(columnName)
            } else if state.columns.count - state.hiddenColumns.count > 1 {
                state.hiddenColumns.insert(columnName)
            }
        }
    }

    func stepPage(forward: Bool) {
        controller.tabRegistry.updateTableTab(id: tabId) { state in
            if forward {
                state.pageOffset += UInt64(state.pageSize)
            } else {
                state.pageOffset = state.pageOffset >= UInt64(state.pageSize)
                    ? state.pageOffset - UInt64(state.pageSize)
                    : 0
            }
        }
        Task { await controller.reloadTableTab(id: tabId) }
    }

    func toggleFilterBar(forceOpen: Bool?) {
        controller.tabRegistry.updateTableTab(id: tabId) { state in
            let nextOpen = forceOpen ?? !state.isFilterBarVisible
            state.isFilterBarVisible = nextOpen
            if nextOpen, state.subViewMode != .data {
                state.subViewMode = .data
            }
        }
        syncDraftsFromState()
    }

    func syncDraftsFromState() {
        guard let state = tabState else { return }
        if state.filters.isEmpty {
            let defaultCol = state.columns.first?.name ?? ""
            filterDraftRows = [FilterDraftRow(columnName: defaultCol)]
        } else {
            filterDraftRows = state.filters.map(FilterDraftRow.from)
        }
    }

    func applyFilterDrafts() {
        let conditions = filterDraftRows.compactMap { $0.toAppFilterCondition() }
        controller.tabRegistry.updateTableTab(id: tabId) {
            $0.filters = conditions
            $0.pageOffset = 0
        }
        Task { await controller.reloadTableTab(id: tabId) }
    }

    func clearFilters() {
        let defaultCol = tabState?.columns.first?.name ?? ""
        filterDraftRows = [FilterDraftRow(columnName: defaultCol)]
        controller.tabRegistry.updateTableTab(id: tabId) {
            $0.filters = []
            $0.pageOffset = 0
        }
        Task { await controller.reloadTableTab(id: tabId) }
    }

    func applyQuickFilter(columnName: String, value: AppTypedValue) {
        let condition = if value == .null {
            AppFilterCondition(columnName: columnName, filterOp: .isNull, value: nil)
        } else {
            AppFilterCondition(columnName: columnName, filterOp: .equal, value: value)
        }
        controller.tabRegistry.updateTableTab(id: tabId) {
            $0.filters = [condition]
            $0.isFilterBarVisible = true
            $0.pageOffset = 0
        }
        syncDraftsFromState()
        Task { await controller.reloadTableTab(id: tabId) }
    }

    func handleHeaderSortClick(columnName: String, currentSorts: [AppSortSpec]) {
        let nextSorts = GridColumnLayoutHelper.nextSortState(
            clickedColumn: columnName,
            currentSorts: currentSorts
        )
        controller.tabRegistry.updateTableTab(id: tabId) {
            $0.sorts = nextSorts
            $0.pageOffset = 0
        }
        Task { await controller.reloadTableTab(id: tabId) }
    }

    func handleEscape(state: TableTabDocumentState) {
        if state.isFilterBarVisible {
            toggleFilterBar(forceOpen: false)
            focusToken &+= 1
        } else if controller.isInspectorOpen {
            controller.isInspectorOpen = false
            focusToken &+= 1
        }
    }

    func copyRowAsJson(state: TableTabDocumentState, rowIndex: Int) {
        guard rowIndex >= 0, rowIndex < state.rows.count else { return }
        let json = GridColumnLayoutHelper.rowAsPrettyJson(
            columns: state.columns,
            row: state.rows[rowIndex]
        )
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(json, forType: .string)
        controller.statusMessage = "已复制整行为 JSON（\(String(json.count)) 字符）"
    }
}
