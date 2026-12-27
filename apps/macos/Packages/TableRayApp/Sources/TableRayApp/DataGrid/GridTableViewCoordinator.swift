import AppKit

/// Coordinator managing `NSTableView` data source, column layout, sorting indicators,
/// visible-column culling (`ADR-0009`), and context menus for `GridTableViewRepresentable`.
public extension GridTableViewRepresentable {
    @MainActor
    final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate {
        var parent: GridTableViewRepresentable
        weak var tableView: TableRayGridTableView?
        var lastFocusToken: UInt64 = 0
        var currentColumnSignature: [String] = []
        var currentRowCount: Int = 0
        var currentPageOffset: UInt64 = 0
        var currentFontSize: CGFloat = 12
        var lastFocusedRow: Int?
        var lastFocusedCol: Int = 0
        var lastEditDraft: TableEditDraft?
        var isSyncingColumns = false
        var visibleDataColumns: [AppColumnMeta] = []

        init(parent: GridTableViewRepresentable) {
            self.parent = parent
        }

        func bindCallbacks(on tableView: TableRayGridTableView) {
            tableView.onSpacePressed = parent.onSpacePressed
            tableView.onEscapePressed = parent.onEscapePressed
            tableView.onCopyShortcut = { [weak self] in self?.triggerCopyCurrentCell() }
            tableView.onPasteShortcut = { [weak self] text in self?.parent.onPasteTsv?(text) }
            tableView.onUndoShortcut = { [weak self] in self?.parent.onUndoDraft?() }
            tableView.onReturnPressed = parent.onEditCell.map { handler in
                { [weak self] in
                    guard let self, let row = parent.selectedRowIndex else { return }
                    handler(row, parent.selectedColumnIndex)
                }
            }
            tableView.onCellClicked = { [weak self] row, tableColIdx in
                self?.handleCellClick(row: row, tableColIdx: tableColIdx)
            }
            tableView.onCellDoubleClicked = { [weak self] row, tableColIdx in
                guard let self,
                      let ordinal = resolveDataOrdinal(forTableColumnIndex: tableColIdx)
                else { return }
                parent.onEditCell?(row, ordinal)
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
            addRowNumberColumnIfNeeded(to: tableView, rowCount: rows.count)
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
        func syncRowState(rows: [AppTypedRow], pageOffset: UInt64) -> Bool {
            let changed = rows.count != currentRowCount || pageOffset != currentPageOffset
            currentRowCount = rows.count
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

        public func numberOfRows(in _: NSTableView) -> Int {
            parent.rows.count
        }

        public func tableView(
            _ tableView: NSTableView,
            viewFor tableColumn: NSTableColumn?,
            row: Int
        ) -> NSView? {
            guard let tableColumn, row >= 0, row < parent.rows.count else { return nil }
            let colIndex = tableView.column(withIdentifier: tableColumn.identifier)
            guard colIndex >= 0 else { return nil }

            if tableColumn.identifier == GridColumnLayoutHelper.rowNumberColumnIdentifier {
                return makeRowNumberCell(in: tableView, row: row)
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
            return makeDataCell(in: tableView, row: row, ordinalIdx: ordinalIdx)
        }

        public func tableView(_: NSTableView, didClick tableColumn: NSTableColumn) {
            guard tableColumn.identifier != GridColumnLayoutHelper.rowNumberColumnIdentifier else { return }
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
            guard let tableView = notification.object as? NSTableView else { return }
            let row = tableView.selectedRow
            if row >= 0 {
                let col = resolveDataOrdinal(forTableColumnIndex: tableView.clickedColumn)
                    ?? parent.selectedColumnIndex
                parent.onSelectCell(row, col)
            }
        }
    }
}

extension GridTableViewRepresentable.Coordinator {
    func buildContextMenu() -> NSMenu {
        let menu = NSMenu()
        menu.addItem(makeMenuItem("精确复制单元格原值 (⌘C)", action: #selector(contextCopyCell)))
        menu.addItem(makeMenuItem("复制整行为 JSON", action: #selector(contextCopyRowJson)))
        menu.addItem(.separator())
        if parent.onEditCell != nil {
            menu.addItem(makeMenuItem("编辑单元格 (↵)", action: #selector(contextEditCell)))
            menu.addItem(makeMenuItem("设为 NULL", action: #selector(contextSetNull)))
            menu.addItem(makeMenuItem("设为空字符串 \"\"", action: #selector(contextSetEmpty)))
            menu.addItem(makeMenuItem("撤销此单元格修改", action: #selector(contextRevertCell)))
            menu.addItem(makeMenuItem("标记 / 取消删除当前行", action: #selector(contextToggleDeleteRow)))
            menu.addItem(.separator())
        }
        menu.addItem(makeMenuItem("在右侧检查器查看整行 (Space)", action: #selector(contextInspectRow)))
        menu.addItem(makeMenuItem("以此值筛选当前列", action: #selector(contextFilterByCell)))
        return menu
    }

    private func addRowNumberColumnIfNeeded(to tableView: NSTableView, rowCount: Int) {
        guard parent.showRowNumbers else { return }
        let rowCol = NSTableColumn(identifier: GridColumnLayoutHelper.rowNumberColumnIdentifier)
        rowCol.title = "#"
        rowCol.headerCell.font = SemanticTokens.gridHeaderNSFont
        rowCol.headerCell.alignment = .center
        rowCol.width = GridColumnLayoutHelper.rowNumberColumnWidth(
            pageOffset: parent.pageOffset,
            rowCount: rowCount
        )
        rowCol.minWidth = 36
        rowCol.maxWidth = 68
        rowCol.resizingMask = []
        tableView.addTableColumn(rowCol)
    }

    private func addDataColumns(
        _ filtered: [AppColumnMeta],
        to tableView: NSTableView,
        sampleRows: [AppTypedRow]
    ) {
        let cellFont = SemanticTokens.gridCellNSFont(size: parent.gridFontSize)
        let headerFont = SemanticTokens.gridHeaderNSFont
        for col in filtered {
            let tableCol = NSTableColumn(
                identifier: NSUserInterfaceItemIdentifier("col_\(col.ordinal)")
            )
            tableCol.title = col.name
            tableCol.headerCell.font = headerFont
            tableCol.headerCell.alignment = .center
            tableCol.width = parent.savedColumnWidths[col.name]
                ?? GridColumnLayoutHelper.estimateInitialWidth(
                    column: col,
                    sampleRows: sampleRows,
                    cellFont: cellFont,
                    headerFont: headerFont
                )
            tableCol.minWidth = 64
            tableView.addTableColumn(tableCol)
        }
    }

    private func makeDataCell(in tableView: NSTableView, row: Int, ordinalIdx: Int) -> TableRayGridCellView {
        let cellId = NSUserInterfaceItemIdentifier("TableRayGridDataCell")
        let cell = (tableView.makeView(withIdentifier: cellId, owner: nil) as? TableRayGridCellView)
            ?? {
                let view = TableRayGridCellView()
                view.identifier = cellId
                return view
            }()

        let rowValues = parent.rows[row].values
        let baseValue = ordinalIdx < rowValues.count ? rowValues[ordinalIdx] : .null
        let value = parent.editDraft?.effectiveValue(
            rowIndex: row,
            columnOrdinal: ordinalIdx,
            baseline: baseValue
        ) ?? baseValue
        let badge = parent.editDraft?.badge(rowIndex: row, columnOrdinal: ordinalIdx)
        let display = TypedValueFormatter.gridDisplay(for: value)
        cell.label.stringValue = badge.map { "\($0.symbolText) \(display.text)" } ?? display.text
        cell.label.font = display.isSentinel
            ? SemanticTokens.gridSentinelNSFont(size: max(11, parent.gridFontSize - 0.5))
            : SemanticTokens.gridCellNSFont(size: parent.gridFontSize)
        cell.label.textColor = display.isSentinel ? .tertiaryLabelColor : .labelColor
        cell.label.alignment = display.isNumeric ? .right : .left
        cell.setFocusedCellHighlight(parent.selectedRowIndex == row && parent.selectedColumnIndex == ordinalIdx)
        cell.applyDraftBadge(badge)
        return cell
    }

    private func makeRowNumberCell(in tableView: NSTableView, row: Int) -> TableRayGridCellView {
        let cellId = NSUserInterfaceItemIdentifier("TableRayRowNumberCell")
        let cell = (tableView.makeView(withIdentifier: cellId, owner: nil) as? TableRayGridCellView)
            ?? {
                let view = TableRayGridCellView()
                view.identifier = cellId
                view.label.font = SemanticTokens.gridRowNumberNSFont
                view.label.textColor = .tertiaryLabelColor
                view.label.alignment = .right
                return view
            }()
        let rowNum = String(parent.pageOffset + UInt64(row) + 1)
        let isDeleted = parent.editDraft?.deletedRowIndices.contains(row) ?? false
        let isConflict = parent.editDraft?.conflictDeletedRows.contains(row) ?? false
        if isConflict {
            cell.label.stringValue = "! \(rowNum)"
            cell.applyDraftBadge(.conflict)
        } else if isDeleted {
            cell.label.stringValue = "− \(rowNum)"
            cell.applyDraftBadge(.deleted)
        } else {
            cell.label.stringValue = rowNum
            cell.applyDraftBadge(nil)
        }
        cell.setFocusedCellHighlight(false)
        return cell
    }

    private func updateRowNumberWidthIfNeeded() {
        guard parent.showRowNumbers,
              let tableView,
              let rowCol = tableView.tableColumn(withIdentifier: GridColumnLayoutHelper.rowNumberColumnIdentifier)
        else { return }
        rowCol.width = GridColumnLayoutHelper.rowNumberColumnWidth(
            pageOffset: parent.pageOffset,
            rowCount: parent.rows.count
        )
    }

    private func handleCellClick(row: Int, tableColIdx: Int) {
        guard let ordinal = resolveDataOrdinal(forTableColumnIndex: tableColIdx) else { return }
        parent.onSelectCell(row, ordinal)
    }

    private func resolveDataOrdinal(forTableColumnIndex tableColIdx: Int) -> Int? {
        guard tableColIdx >= 0 else { return nil }
        let offset = parent.showRowNumbers ? tableColIdx - 1 : tableColIdx
        guard offset >= 0, offset < visibleDataColumns.count else { return nil }
        return Int(visibleDataColumns[offset].ordinal)
    }

    private func targetRowAndOrdinal() -> (Int, Int)? {
        guard let tableView else { return nil }
        let row = tableView.clickedRow >= 0 ? tableView.clickedRow : tableView.selectedRow
        guard row >= 0, row < parent.rows.count else { return nil }
        let ordinal = resolveDataOrdinal(forTableColumnIndex: tableView.clickedColumn)
            ?? parent.selectedColumnIndex
        return (row, ordinal)
    }

    private func triggerCopyCurrentCell() {
        guard let row = parent.selectedRowIndex, row >= 0, row < parent.rows.count else { return }
        let ordinal = parent.selectedColumnIndex
        if let onCopyCell = parent.onCopyCell {
            onCopyCell(row, ordinal)
        } else if ordinal < parent.rows[row].values.count {
            let raw = LosslessClipboardFormatter.rawCopyString(for: parent.rows[row].values[ordinal])
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(raw, forType: .string)
        }
    }

    private func makeMenuItem(_ title: String, action: Selector) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
        item.target = self
        return item
    }

    @objc private func contextCopyCell() {
        guard let (row, ordinal) = targetRowAndOrdinal() else { return }
        if let onCopyCell = parent.onCopyCell {
            onCopyCell(row, ordinal)
        } else if ordinal < parent.rows[row].values.count {
            let raw = LosslessClipboardFormatter.rawCopyString(for: parent.rows[row].values[ordinal])
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(raw, forType: .string)
        }
    }

    @objc private func contextCopyRowJson() {
        guard let (row, _) = targetRowAndOrdinal() else { return }
        if let onCopyRowAsJson = parent.onCopyRowAsJson {
            onCopyRowAsJson(row)
        } else {
            let json = GridColumnLayoutHelper.rowAsPrettyJson(
                columns: parent.columns,
                row: parent.rows[row]
            )
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(json, forType: .string)
        }
    }

    @objc private func contextInspectRow() {
        guard let (row, ordinal) = targetRowAndOrdinal() else { return }
        parent.onSelectCell(row, ordinal)
        parent.onSpacePressed()
    }

    @objc private func contextFilterByCell() {
        guard let (row, ordinal) = targetRowAndOrdinal(),
              let colMeta = parent.columns.first(where: { Int($0.ordinal) == ordinal }),
              ordinal < parent.rows[row].values.count
        else { return }
        parent.onFilterByCellValue?(colMeta.name, parent.rows[row].values[ordinal])
    }

    @objc private func contextEditCell() {
        if let (row, ordinal) = targetRowAndOrdinal() { parent.onEditCell?(row, ordinal) }
    }

    @objc private func contextSetNull() {
        if let (row, ordinal) = targetRowAndOrdinal() { parent.onSetNullCell?(row, ordinal) }
    }

    @objc private func contextSetEmpty() {
        if let (row, ordinal) = targetRowAndOrdinal() { parent.onSetEmptyCell?(row, ordinal) }
    }

    @objc private func contextRevertCell() {
        if let (row, ordinal) = targetRowAndOrdinal() { parent.onRevertCell?(row, ordinal) }
    }

    @objc private func contextToggleDeleteRow() {
        if let (row, _) = targetRowAndOrdinal() { parent.onToggleDeleteRow?(row) }
    }
}
