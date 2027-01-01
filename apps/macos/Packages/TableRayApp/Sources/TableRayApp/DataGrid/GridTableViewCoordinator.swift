import AppKit

/// Coordinator managing `NSTableView` data source, unified existing+inserted row rendering,
/// column layout, sorting indicators, visible-column culling (`ADR-0009`), and inline editing.
public extension GridTableViewRepresentable {
    @MainActor
    final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate {
        var parent: GridTableViewRepresentable
        weak var tableView: TableRayGridTableView?
        var lastFocusToken: UInt64 = 0
        var lastScrollToken: UInt64 = 0
        var currentColumnSignature: [String] = []
        var currentTotalRowCount: Int = 0
        var currentPageOffset: UInt64 = 0
        var currentFontSize: CGFloat = 12
        var lastFocusedRow: Int?
        var lastFocusedCol: Int = 0
        var lastEditDraft: TableEditDraft?
        var isSyncingColumns = false
        var isProgrammaticSelection = false
        var visibleDataColumns: [AppColumnMeta] = []
        var activeInlineSession: InlineEditSession?

        init(parent: GridTableViewRepresentable) {
            self.parent = parent
        }

        var totalRowCount: Int {
            parent.rows.count + (parent.editDraft?.insertedRows.count ?? 0)
        }

        func rowKind(for gridRow: Int) -> GridRowKind? {
            guard gridRow >= 0 else { return nil }
            if gridRow < parent.rows.count {
                return .existing(gridRow)
            }
            let insIdx = gridRow - parent.rows.count
            let insCount = parent.editDraft?.insertedRows.count ?? 0
            guard insIdx >= 0, insIdx < insCount else { return nil }
            return .inserted(insIdx)
        }

        func bindCallbacks(on tableView: TableRayGridTableView) {
            tableView.onSpacePressed = parent.onSpacePressed
            tableView.onEscapePressed = parent.onEscapePressed
            tableView.onCopyShortcut = { [weak self] in self?.triggerCopyCurrentCell() }
            tableView.onPasteShortcut = { [weak self] text in self?.parent.onPasteTsv?(text) }
            tableView.onUndoShortcut = { [weak self] in self?.parent.onUndoDraft?() }
            tableView.onDeleteRowShortcut = { [weak self] in self?.triggerDeleteSelectedRow() }
            tableView.onTabPressed = { [weak self] reverse in
                self?.moveColumnFocusFromSelection(delta: reverse ? -1 : 1)
            }
            tableView.onHorizontalArrow = { [weak self] delta in
                self?.moveColumnFocusFromSelection(delta: delta)
            }
            bindEditCallbacks(on: tableView)
        }

        private func moveColumnFocusFromSelection(delta: Int) {
            moveColumnFocus(
                fromRow: parent.selectedRowIndex ?? 0,
                fromOrdinal: parent.selectedColumnIndex,
                delta: delta,
                beginInlineEdit: false
            )
        }

        private func bindEditCallbacks(on tableView: TableRayGridTableView) {
            tableView.onReturnPressed = parent.onEditCell != nil
                ? { [weak self] openSheet in
                    guard let self, let row = parent.selectedRowIndex else { return }
                    startEditingCell(
                        gridRow: row,
                        columnOrdinal: parent.selectedColumnIndex,
                        forceSheet: openSheet,
                        initialTypedText: nil
                    )
                }
                : nil
            tableView.onPrintableCharTyped = parent.onCommitInlineValue != nil
                ? { [weak self] chars in
                    guard let self, let row = parent.selectedRowIndex else { return }
                    startEditingCell(
                        gridRow: row,
                        columnOrdinal: parent.selectedColumnIndex,
                        forceSheet: false,
                        initialTypedText: chars
                    )
                }
                : nil
            tableView.onCellClicked = { [weak self] row, tableColIdx in
                self?.handleCellClick(row: row, tableColIdx: tableColIdx)
            }
            tableView.onCellDoubleClicked = { [weak self] row, tableColIdx in
                guard let self,
                      let ordinal = resolveDataOrdinal(forTableColumnIndex: tableColIdx)
                else { return }
                startEditingCell(
                    gridRow: row,
                    columnOrdinal: ordinal,
                    forceSheet: false,
                    initialTypedText: nil
                )
            }
        }

        @discardableResult
        func syncColumns(_ columns: [AppColumnMeta], rows: [AppTypedRow]) -> Bool {
            let filtered = columns.filter { !parent.hiddenColumns.contains($0.name) }
            let signature = [parent.showRowNumbers ? "__row__" : ""]
                + filtered.map { "\($0.ordinal):\($0.name):\($0.dialectType)" }
            guard signature != currentColumnSignature, let tableView else {
                updateRowNumberWidthIfNeeded()
                return false
            }
            currentColumnSignature = signature
            visibleDataColumns = filtered
            isSyncingColumns = true
            defer { isSyncingColumns = false }

            for existing in tableView.tableColumns.reversed() {
                tableView.removeTableColumn(existing)
            }
            addRowNumberColumnIfNeeded(to: tableView, rowCount: totalRowCount)
            addDataColumns(filtered, to: tableView, sampleRows: rows)
            return true
        }

        func syncSortIndicator(_ sort: AppSortSpec?) {
            guard let tableView else { return }
            let upImg = NSImage(systemSymbolName: "chevron.up", accessibilityDescription: "升序")
            let downImg = NSImage(systemSymbolName: "chevron.down", accessibilityDescription: "降序")
            for tableCol in tableView.tableColumns {
                guard tableCol.identifier != GridColumnLayoutHelper.rowNumberColumnIdentifier else { continue }
                if let sort, tableCol.title == sort.columnName {
                    tableView.setIndicatorImage(sort.ascending ? upImg : downImg, in: tableCol)
                } else {
                    tableView.setIndicatorImage(nil, in: tableCol)
                }
            }
        }

        @discardableResult
        func syncRowState(totalRowCount: Int, pageOffset: UInt64) -> Bool {
            let changed = totalRowCount != currentTotalRowCount || pageOffset != currentPageOffset
            currentTotalRowCount = totalRowCount
            currentPageOffset = pageOffset
            if changed {
                updateRowNumberWidthIfNeeded()
            }
            return changed
        }

        @discardableResult
        func syncFontSize(_ newSize: CGFloat) -> Bool {
            guard newSize != currentFontSize else { return false }
            currentFontSize = newSize
            return true
        }

        @discardableResult
        func syncFocusedCell(row: Int?, col: Int) -> Bool {
            let changed = row != lastFocusedRow || col != lastFocusedCol
            lastFocusedRow = row
            lastFocusedCol = col
            return changed
        }

        @discardableResult
        func syncEditDraft(_ draft: TableEditDraft?) -> Bool {
            let changed = draft != lastEditDraft
            lastEditDraft = draft
            return changed
        }

        func scrollSelectedCellIntoView() {
            guard let tableView,
                  let row = parent.selectedRowIndex,
                  row >= 0, row < totalRowCount
            else { return }
            tableView.scrollRowToVisible(row)
            if let tableCol = tableColumnIndex(forDataOrdinal: parent.selectedColumnIndex) {
                tableView.scrollColumnToVisible(tableCol)
            }
        }

        public func numberOfRows(in _: NSTableView) -> Int {
            totalRowCount
        }

        public func tableView(_ tableView: NSTableView, rowViewForRow _: Int) -> NSTableRowView? {
            let rowId = NSUserInterfaceItemIdentifier("TableRayGridRowView")
            if let reused = tableView.makeView(withIdentifier: rowId, owner: nil) as? TableRayGridRowView {
                return reused
            }
            let rowView = TableRayGridRowView()
            rowView.identifier = rowId
            return rowView
        }

        public func tableView(
            _ tableView: NSTableView,
            viewFor tableColumn: NSTableColumn?,
            row: Int
        ) -> NSView? {
            guard let tableColumn, let kind = rowKind(for: row) else { return nil }
            let colIndex = tableView.column(withIdentifier: tableColumn.identifier)
            guard colIndex >= 0 else { return nil }

            if tableColumn.identifier == GridColumnLayoutHelper.rowNumberColumnIdentifier {
                return makeRowNumberCell(in: tableView, gridRow: row, kind: kind)
            }

            // ADR-0009 Level-1 optimization: cull off-screen columns outside visibleRect + buffer.
            let colRect = tableView.rect(ofColumn: colIndex)
            let visibleX = tableView.visibleRect.insetBy(dx: -240, dy: 0)
            if !visibleX.isEmpty, !colRect.intersects(visibleX) {
                return nil
            }

            let dataColOffset = parent.showRowNumbers ? colIndex - 1 : colIndex
            guard dataColOffset >= 0, dataColOffset < visibleDataColumns.count else { return nil }
            let ordinalIdx = Int(visibleDataColumns[dataColOffset].ordinal)
            return makeDataCell(in: tableView, gridRow: row, kind: kind, ordinalIdx: ordinalIdx)
        }

        public func tableView(_: NSTableView, didClick tableColumn: NSTableColumn) {
            guard tableColumn.identifier != GridColumnLayoutHelper.rowNumberColumnIdentifier else { return }
            finishActiveInlineEdit(commit: true)
            parent.onColumnHeaderClick?(tableColumn.title)
        }

        public func tableViewColumnDidResize(_ notification: Notification) {
            guard !isSyncingColumns,
                  let col = notification.userInfo?["NSTableColumn"] as? NSTableColumn,
                  col.identifier != GridColumnLayoutHelper.rowNumberColumnIdentifier
            else { return }
            parent.onColumnWidthChanged?(col.title, col.width)
        }

        public func tableViewSelectionDidChange(_ notification: Notification) {
            guard !isProgrammaticSelection,
                  let tableView = notification.object as? NSTableView
            else { return }
            let indexes = Set(tableView.selectedRowIndexes.filter { $0 >= 0 && $0 < totalRowCount })
            parent.onSelectionIndexesChanged?(indexes)
            let row = tableView.selectedRow
            if row >= 0, row < totalRowCount {
                let col = resolveDataOrdinal(forTableColumnIndex: tableView.clickedColumn)
                    ?? parent.selectedColumnIndex
                parent.onSelectCell(row, col)
            }
        }
    }
}

extension GridTableViewRepresentable.Coordinator {
    func reloadVisibleCellsPreservingInlineEditor() {
        guard let tableView else { return }
        let visibleRows = tableView.rows(in: tableView.visibleRect)
        guard visibleRows.length > 0 else { return }
        let visibleRowRange = visibleRows.location ..< NSMaxRange(visibleRows)
        let allCols = IndexSet(integersIn: 0 ..< tableView.numberOfColumns)

        guard let session = activeInlineSession,
              let editingTableCol = tableColumnIndex(forDataOrdinal: session.columnOrdinal)
        else {
            tableView.reloadData(forRowIndexes: IndexSet(integersIn: visibleRowRange), columnIndexes: allCols)
            return
        }

        var otherRows = IndexSet(integersIn: visibleRowRange)
        otherRows.remove(session.gridRow)
        if !otherRows.isEmpty {
            tableView.reloadData(forRowIndexes: otherRows, columnIndexes: allCols)
        }
        // Never call `reloadData(forRowIndexes:)` on the row hosting the active field editor —
        // AppKit tears down the row's field editor even when the edited column is excluded.
        // Update sibling cells on the edited row directly in place instead.
        if visibleRowRange.contains(session.gridRow), let kind = rowKind(for: session.gridRow) {
            refreshRowCellsInPlace(
                in: tableView,
                gridRow: session.gridRow,
                kind: kind,
                excludingTableColumn: editingTableCol
            )
        }
    }

    private func refreshRowCellsInPlace(
        in tableView: NSTableView,
        gridRow: Int,
        kind: GridRowKind,
        excludingTableColumn excludedCol: Int
    ) {
        for colIdx in 0 ..< tableView.numberOfColumns where colIdx != excludedCol {
            guard let cell = tableView.view(atColumn: colIdx, row: gridRow, makeIfNecessary: false)
                as? TableRayGridCellView
            else { continue }
            let tableCol = tableView.tableColumns[colIdx]
            if tableCol.identifier == GridColumnLayoutHelper.rowNumberColumnIdentifier {
                configureRowNumberCell(cell, gridRow: gridRow, kind: kind)
            } else if let ordinal = resolveDataOrdinal(forTableColumnIndex: colIdx) {
                configureDataCell(cell, gridRow: gridRow, kind: kind, ordinalIdx: ordinal)
            }
        }
    }

    func updateRowNumberWidthIfNeeded() {
        guard parent.showRowNumbers,
              let tableView,
              let rowCol = tableView.tableColumn(withIdentifier: GridColumnLayoutHelper.rowNumberColumnIdentifier)
        else { return }
        rowCol.width = max(
            48,
            GridColumnLayoutHelper.rowNumberColumnWidth(
                pageOffset: parent.pageOffset,
                rowCount: max(totalRowCount, 1)
            )
        )
    }

    func handleCellClick(row: Int, tableColIdx: Int) {
        guard let ordinal = resolveDataOrdinal(forTableColumnIndex: tableColIdx) else { return }
        if let session = activeInlineSession, session.gridRow != row || session.columnOrdinal != ordinal {
            finishActiveInlineEdit(commit: true)
        }
        parent.onSelectCell(row, ordinal)
    }

    func resolveDataOrdinal(forTableColumnIndex tableColIdx: Int) -> Int? {
        guard tableColIdx >= 0 else { return nil }
        let offset = parent.showRowNumbers ? tableColIdx - 1 : tableColIdx
        guard offset >= 0, offset < visibleDataColumns.count else { return nil }
        return Int(visibleDataColumns[offset].ordinal)
    }

    func tableColumnIndex(forDataOrdinal ordinal: Int) -> Int? {
        guard let visIdx = visibleDataColumns.firstIndex(where: { Int($0.ordinal) == ordinal }) else {
            return nil
        }
        return parent.showRowNumbers ? visIdx + 1 : visIdx
    }

    func targetRowAndOrdinal() -> (Int, Int)? {
        guard let tableView else { return nil }
        let row = tableView.clickedRow >= 0 ? tableView.clickedRow : tableView.selectedRow
        guard row >= 0, row < totalRowCount else { return nil }
        let ordinal = resolveDataOrdinal(forTableColumnIndex: tableView.clickedColumn)
            ?? parent.selectedColumnIndex
        return (row, ordinal)
    }
}
