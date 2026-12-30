import AppKit

/// DataSource, Delegate, selection syncing, and column resizing for `StructureGridRepresentable`.
@MainActor
final class StructureGridCoordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSMenuDelegate {
    var parent: StructureGridRepresentable
    weak var tableView: TableRayGridTableView?

    private(set) var rows: [StructureGridRowModel] = []
    private var lastSnapshotDigest = ""
    private var lastDraft = TableSchemaDraftState()
    private var lastFilterText = ""
    private var lastFocusedRow: Int?
    private var lastFocusedCol: Int = 1
    private var lastScrollToken: UInt64 = 0
    private var lastFocusToken: UInt64 = 0
    private var lastGridFontSize: CGFloat = 12
    private var isSyncingColumns = false

    final class ActiveTextEdit {
        let row: Int
        let column: StructureGridColumnId
        weak var cellView: TableRayGridCellView?
        var isFinalized = false

        init(row: Int, column: StructureGridColumnId, cellView: TableRayGridCellView) {
            self.row = row
            self.column = column
            self.cellView = cellView
        }
    }

    final class ActiveComboEdit {
        let row: Int
        weak var cellView: TableRayGridCellView?
        weak var comboBox: NSComboBox?
        var isFinalized = false

        init(row: Int, cellView: TableRayGridCellView, comboBox: NSComboBox) {
            self.row = row
            self.cellView = cellView
            self.comboBox = comboBox
        }
    }

    var activeTextEdit: ActiveTextEdit?
    var activeComboEdit: ActiveComboEdit?

    init(parent: StructureGridRepresentable) {
        self.parent = parent
        lastGridFontSize = parent.gridFontSize
    }

    func syncFontSizeIfNeeded() {
        guard abs(lastGridFontSize - parent.gridFontSize) > 0.25 else { return }
        lastGridFontSize = parent.gridFontSize
        tableView?.reloadData()
    }

    func setupColumnsIfNeeded() {
        guard let tableView, tableView.tableColumns.isEmpty else { return }
        isSyncingColumns = true
        defer { isSyncingColumns = false }

        for colId in StructureGridColumnId.allCases {
            let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(colId.rawValue))
            column.width = parent.savedColumnWidths[colId.storageKey] ?? colId.defaultWidth
            column.minWidth = colId.minWidth
            column.maxWidth = colId == .rowNumber ? 64 : 600
            column.resizingMask = colId == .rowNumber ? [] : .userResizingMask
            let headerCell = NSTableHeaderCell(textCell: colId.title)
            headerCell.font = SemanticTokens.gridHeaderNSFont
            headerCell.alignment = .center
            column.headerCell = headerCell
            tableView.addTableColumn(column)
        }
    }

    func bindCallbacks(on tableView: TableRayGridTableView) {
        tableView.onSpacePressed = { [weak self] in self?.handleSpaceKey() }
        tableView.onEscapePressed = { [weak self] in self?.handleEscapeKey() }
        tableView.onUndoShortcut = { [weak self] in self?.parent.onUndoDraft() }
        tableView.onDeleteRowShortcut = { [weak self] in self?.parent.onDeleteSelected() }
        tableView.onCopyShortcut = { [weak self] in self?.copyFocusedCellText() }
        tableView.onCellClicked = nil
        tableView.onCellClickedAtPoint = { [weak self] row, col, point in
            self?.handleCellClick(row: row, tableCol: col, pointInCell: point)
        }
        tableView.onCellDoubleClicked = { [weak self] row, col in
            self?.beginEditForCell(row: row, tableCol: col, initialTypedText: nil)
        }
        tableView.onReturnPressed = { [weak self] _ in
            guard let self, let row = parent.selectedRowIndex else { return }
            beginEditForCell(row: row, tableCol: parent.selectedColumnIndex, initialTypedText: nil)
        }
        tableView.onTabPressed = { [weak self] isShift in
            self?.moveFocusHorizontally(delta: isShift ? -1 : 1, beginEdit: false)
        }
        tableView.onHorizontalArrow = { [weak self] delta in
            self?.moveFocusHorizontally(delta: delta, beginEdit: false)
        }
        tableView.onPrintableCharTyped = { [weak self] text in
            guard let self, let row = parent.selectedRowIndex else { return }
            beginEditForCell(row: row, tableCol: parent.selectedColumnIndex, initialTypedText: text)
        }
    }

    func syncData() {
        let query = parent.filterText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let changed = lastSnapshotDigest != parent.snapshot.schemaDigest
            || lastDraft != parent.draft
            || lastFilterText != query
        guard changed else { return }

        lastSnapshotDigest = parent.snapshot.schemaDigest
        lastDraft = parent.draft
        lastFilterText = query

        var built: [StructureGridRowModel] = []
        for col in parent.snapshot.columns where matchesFilter(col: col, query: query) {
            built.append(.existing(col))
        }
        for addCol in parent.draft.addColumns {
            built.append(.added(addCol))
        }
        rows = built
        if activeTextEdit == nil, activeComboEdit == nil {
            tableView?.reloadData()
        }
    }

    private func matchesFilter(col: AppColumnSchemaSpec, query: String) -> Bool {
        guard !query.isEmpty else { return true }
        let alter = parent.draft.alterColumns.first { $0.originalName == col.name }
        let effName = (alter?.newName ?? col.name).lowercased()
        let effType = (alter?.dataType ?? col.dataType).lowercased()
        let effComment = (alter?.comment ?? col.comment ?? "").lowercased()
        return effName.contains(query) || effType.contains(query) || effComment.contains(query)
    }

    func syncSelectionAndFocus() {
        guard let tableView else { return }
        syncFocusedRowIfChanged(tableView: tableView)
        if parent.scrollToSelectionToken != lastScrollToken {
            lastScrollToken = parent.scrollToSelectionToken
            if let sel = parent.selectedRowIndex, sel >= 0, sel < rows.count {
                tableView.scrollRowToVisible(sel)
            }
        }
        if parent.focusRestoreToken != lastFocusToken {
            lastFocusToken = parent.focusRestoreToken
            tableView.window?.makeFirstResponder(tableView)
        }
    }

    private func syncFocusedRowIfChanged(tableView: TableRayGridTableView) {
        guard lastFocusedRow != parent.selectedRowIndex || lastFocusedCol != parent.selectedColumnIndex else {
            return
        }
        let prevRow = lastFocusedRow
        lastFocusedRow = parent.selectedRowIndex
        lastFocusedCol = parent.selectedColumnIndex

        if let sel = parent.selectedRowIndex, sel >= 0, sel < rows.count {
            if tableView.selectedRow != sel {
                tableView.selectRowIndexes(IndexSet(integer: sel), byExtendingSelection: false)
            }
        } else if tableView.selectedRow >= 0 {
            tableView.deselectAll(nil)
        }

        guard activeTextEdit == nil, activeComboEdit == nil else { return }
        var reloadRows = IndexSet()
        if let prevRow, prevRow >= 0, prevRow < rows.count { reloadRows.insert(prevRow) }
        if let cur = parent.selectedRowIndex, cur >= 0, cur < rows.count { reloadRows.insert(cur) }
        if !reloadRows.isEmpty {
            tableView.reloadData(
                forRowIndexes: reloadRows,
                columnIndexes: IndexSet(integersIn: 0 ..< tableView.numberOfColumns)
            )
        }
    }

    func numberOfRows(in _: NSTableView) -> Int {
        rows.count
    }

    func tableView(_ tableView: NSTableView, rowViewForRow _: Int) -> NSTableRowView? {
        let rowId = NSUserInterfaceItemIdentifier("TableRayGridRowView")
        if let reused = tableView.makeView(withIdentifier: rowId, owner: nil) as? TableRayGridRowView {
            return reused
        }
        let rowView = TableRayGridRowView()
        rowView.identifier = rowId
        return rowView
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard let tableView = notification.object as? NSTableView else { return }
        let row = tableView.selectedRow
        if row >= 0, row < rows.count, row != parent.selectedRowIndex {
            parent.onSelectCell(row, max(1, parent.selectedColumnIndex))
        }
    }

    func tableViewColumnDidResize(_ notification: Notification) {
        guard !isSyncingColumns,
              let column = notification.userInfo?["NSTableColumn"] as? NSTableColumn,
              let colId = StructureGridColumnId(rawValue: column.identifier.rawValue),
              colId != .rowNumber
        else { return }
        parent.onColumnWidthChanged(colId.storageKey, column.width)
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard let tableColumn,
              let colId = StructureGridColumnId(rawValue: tableColumn.identifier.rawValue),
              row >= 0, row < rows.count
        else { return nil }

        let cellId = NSUserInterfaceItemIdentifier("StructureCell_\(colId.rawValue)")
        let cell = (tableView.makeView(withIdentifier: cellId, owner: self) as? TableRayGridCellView)
            ?? TableRayGridCellView()
        cell.identifier = cellId
        cell.endInlineEdit()
        cell.endComboBoxEdit()
        cell.clearCheckbox()

        configureCell(cell: cell, column: colId, rowIndex: row, model: rows[row])
        let isEmphasized = (tableView as? TableRayGridTableView)?.isGridEmphasized ?? false
        let isSelectedRow = parent.selectedRowIndex == row
        let isFocused = isSelectedRow && parent.selectedColumnIndex == columnIndex(for: colId)
        cell.setRowNumberGutter(colId == .rowNumber, isSelected: isSelectedRow, isEmphasized: isEmphasized)
        cell.setFocusedCellHighlight(isFocused && colId != .rowNumber, isEmphasized: isEmphasized)
        return cell
    }

    func columnIndex(for colId: StructureGridColumnId) -> Int {
        StructureGridColumnId.allCases.firstIndex(of: colId) ?? 1
    }

    func columnId(for tableCol: Int) -> StructureGridColumnId? {
        let all = StructureGridColumnId.allCases
        guard tableCol >= 0, tableCol < all.count else { return nil }
        return all[tableCol]
    }
}
