import AppKit
import SwiftUI

/// Staged draft actions, insert/duplicate handlers, draft-guarded navigation, and filter/sort helpers
/// for `PaginatedTableTabView`.
extension PaginatedTableTabView {
    var draftGuardAlertBinding: Binding<Bool> {
        Binding(
            get: { pendingDraftGuardAction != nil },
            set: { if !$0 { pendingDraftGuardAction = nil } }
        )
    }

    var draftGuardAlertTitle: String {
        let label = pendingDraftGuardAction?.actionLabel ?? "刷新"
        return "当前表存在未提交的本地暂存修改，确定要\(label)吗？"
    }

    func draftGuardAlertMessage(state: TableTabDocumentState) -> String {
        "\(state.editDraft.summaryText)。继续执行将放弃这些本地暂存修改，不会写入数据库。"
    }

    @ViewBuilder
    func draftGuardAlertActions(state: TableTabDocumentState) -> some View {
        Button("返回当前草稿", role: .cancel) {
            pendingDraftGuardAction = nil
        }
        Button("审查变更 (⌘⇧P)") {
            pendingDraftGuardAction = nil
            openReview(state: state)
        }
        Button("放弃本地暂存并继续", role: .destructive) {
            guard let action = pendingDraftGuardAction else { return }
            pendingDraftGuardAction = nil
            discardAllDrafts(state: state)
            performNavigationAction(action)
        }
    }

    func requestDraftGuarded(_ action: PendingDraftNavigationAction, state: TableTabDocumentState) {
        if state.editDraft.hasChanges {
            pendingDraftGuardAction = action
        } else {
            performNavigationAction(action)
        }
    }

    func performNavigationAction(_ action: PendingDraftNavigationAction) {
        switch action {
        case let .stepPage(forward):
            stepPage(forward: forward)
        case let .sort(columnName, currentSorts):
            handleHeaderSortClick(columnName: columnName, currentSorts: currentSorts)
        case .applyFilters:
            applyFilterDrafts()
        case .clearFilters:
            clearFilters()
        case let .quickFilter(columnName, value):
            applyQuickFilter(columnName: columnName, value: value)
        case .refresh:
            Task { await controller.reloadTableTab(id: tabId) }
        }
    }

    func appendInsertRow(state: TableTabDocumentState) {
        guard let cols = state.editCapability?.columns else { return }
        let visibleCols = state.columns.filter { !state.hiddenColumns.contains($0.name) }
        let preferredCol = TableEditDraft.preferredInsertFocusColumnOrdinal(
            visibleColumns: visibleCols,
            capability: state.editCapability
        )
        controller.tabRegistry.updateTableTab(id: tabId) { tab in
            _ = tab.editDraft.appendInsertedRow(columns: cols)
            tab.selectedRowIndex = tab.rows.count + tab.editDraft.insertedRows.count - 1
            tab.selectedColumnIndex = preferredCol
        }
        scrollToken &+= 1
        focusToken &+= 1
    }

    func duplicateGridRow(_ gridRow: Int, state: TableTabDocumentState) {
        guard let capability = state.editCapability, capability.editable else { return }
        let visibleCols = state.columns.filter { !state.hiddenColumns.contains($0.name) }
        let preferredCol = TableEditDraft.preferredInsertFocusColumnOrdinal(
            visibleColumns: visibleCols,
            capability: capability
        )
        var skippedUnloaded: [String] = []
        controller.tabRegistry.updateTableTab(id: tabId) { tab in
            guard let kind = tab.editDraft.rowKind(forGridRow: gridRow, existingRowCount: tab.rows.count) else {
                return
            }
            switch kind {
            case let .existing(rowIdx):
                let result = tab.editDraft.duplicateExistingRow(
                    tab.rows[rowIdx],
                    columns: tab.columns,
                    capability: capability
                )
                skippedUnloaded = result.skippedUnloadedColumns
            case let .inserted(insIdx):
                _ = tab.editDraft.duplicateInsertedRow(at: insIdx, capability: capability)
            }
            tab.selectedRowIndex = tab.rows.count + tab.editDraft.insertedRows.count - 1
            tab.selectedColumnIndex = preferredCol
        }
        if !skippedUnloaded.isEmpty {
            controller.statusMessage =
                "已复制为新行（超长未加载列 \(skippedUnloaded.joined(separator: "、")) 未复制，请手动填写）。"
        }
        scrollToken &+= 1
        focusToken &+= 1
    }

    func locateFirstInsertedRow(state: TableTabDocumentState) {
        guard !state.editDraft.insertedRows.isEmpty else { return }
        let targetRow = state.rows.count
        controller.tabRegistry.updateTableTab(id: tabId) { tab in
            tab.selectedRowIndex = targetRow
        }
        scrollToken &+= 1
        focusToken &+= 1
    }

    func discardAllDrafts(state: TableTabDocumentState) {
        controller.tabRegistry.updateTableTab(id: tabId) { tab in
            tab.editDraft.clearAll()
            if let sel = tab.selectedRowIndex, sel >= tab.rows.count {
                tab.selectedRowIndex = tab.rows.isEmpty ? nil : tab.rows.count - 1
            }
        }
        if !state.rows.isEmpty {
            focusToken &+= 1
        }
    }

    func openReview(state: TableTabDocumentState) {
        if let capability = state.editCapability {
            let missing = state.editDraft.missingRequiredCells(capability: capability)
            if let first = missing.first {
                let targetGridRow = state.rows.count + first.insertedIndex
                let targetOrdinal = Int(first.column.meta.ordinal)
                let colNames = Array(
                    Set(missing.filter { $0.insertedIndex == first.insertedIndex }.map(\.column.meta.name))
                ).sorted()
                controller.tabRegistry.updateTableTab(id: tabId) { tab in
                    tab.selectedRowIndex = targetGridRow
                    tab.selectedColumnIndex = targetOrdinal
                    tab.editDraft.highlightedMissingCell = CellDraftKey(
                        rowIndex: targetGridRow,
                        columnOrdinal: targetOrdinal
                    )
                }
                controller.statusMessage =
                    "待新增行 +\(first.insertedIndex + 1) 仍有未填写的非空列：\(colNames.joined(separator: "、"))"
                scrollToken &+= 1
                focusToken &+= 1
                return
            }
        }
        Task { await controller.prepareEditReview(tabId: tabId) }
    }

    func selectCell(row: Int, col: Int) {
        controller.tabRegistry.updateTableTab(id: tabId) {
            $0.selectedRowIndex = row
            $0.selectedColumnIndex = col
        }
    }

    func copyCellLosslessly(row: Int, col: Int) {
        Task {
            await controller.copySelectedCellLosslessly(
                tabId: tabId,
                rowOverride: row,
                columnOverride: col
            )
        }
    }

    func openEditor(row: Int, col: Int) {
        Task { await controller.openCellEditor(tabId: tabId, rowIndex: row, columnOrdinal: col) }
    }

    func commitInline(row: Int, col: Int, val: AppTypedValue?) {
        controller.commitInlineCellValue(tabId: tabId, gridRow: row, columnOrdinal: col, newValue: val)
    }

    func setQuickSentinel(row: Int, col: Int, value: AppTypedValue) {
        controller.setCellQuickSentinel(tabId: tabId, rowIndex: row, columnOrdinal: col, value: value)
    }

    func revertCell(row: Int, col: Int) {
        controller.revertGridCell(tabId: tabId, gridRow: row, columnOrdinal: col)
    }

    func toggleDeleteRow(_ row: Int) {
        controller.tabRegistry.updateTableTab(id: tabId) {
            $0.editDraft.toggleDeleteRow(row)
        }
    }

    func removeInsertedRow(at insertedIndex: Int) {
        controller.tabRegistry.updateTableTab(id: tabId) { tab in
            guard insertedIndex >= 0, insertedIndex < tab.editDraft.insertedRows.count else { return }
            let key = tab.editDraft.insertedRows[insertedIndex].clientRowKey
            tab.editDraft.removeInsertedRow(clientRowKey: key)
            let newTotal = tab.rows.count + tab.editDraft.insertedRows.count
            if let sel = tab.selectedRowIndex, sel >= newTotal {
                tab.selectedRowIndex = newTotal > 0 ? newTotal - 1 : nil
            }
        }
    }

    func undoDraft() {
        controller.tabRegistry.updateTableTab(id: tabId) { tab in
            tab.editDraft.undoLast()
            let newTotal = tab.rows.count + tab.editDraft.insertedRows.count
            if let sel = tab.selectedRowIndex, sel >= newTotal {
                tab.selectedRowIndex = newTotal > 0 ? newTotal - 1 : nil
            }
        }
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
