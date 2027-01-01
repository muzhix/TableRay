import AppKit

/// Cell view rendering helpers for `GridTableViewRepresentable.Coordinator` (existing rows + staged insert rows).
extension GridTableViewRepresentable.Coordinator {
    func addRowNumberColumnIfNeeded(to tableView: NSTableView, rowCount: Int) {
        guard parent.showRowNumbers else { return }
        let rowCol = NSTableColumn(identifier: GridColumnLayoutHelper.rowNumberColumnIdentifier)
        rowCol.title = "#"
        rowCol.headerCell.font = SemanticTokens.gridHeaderNSFont
        rowCol.headerCell.alignment = .center
        rowCol.width = max(
            48,
            GridColumnLayoutHelper.rowNumberColumnWidth(
                pageOffset: parent.pageOffset,
                rowCount: max(rowCount, 1)
            )
        )
        rowCol.minWidth = 48
        rowCol.maxWidth = 72
        rowCol.resizingMask = []
        tableView.addTableColumn(rowCol)
    }

    func addDataColumns(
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

    func makeDataCell(
        in tableView: NSTableView,
        gridRow: Int,
        kind: GridRowKind,
        ordinalIdx: Int
    ) -> TableRayGridCellView {
        let cellId = NSUserInterfaceItemIdentifier("TableRayGridDataCell")
        let cell = (tableView.makeView(withIdentifier: cellId, owner: nil) as? TableRayGridCellView)
            ?? {
                let view = TableRayGridCellView()
                view.identifier = cellId
                return view
            }()

        if activeInlineSession?.cellView === cell {
            activeInlineSession?.cellView = nil
        }
        cell.endInlineEdit()

        configureDataCell(cell, gridRow: gridRow, kind: kind, ordinalIdx: ordinalIdx)
        return cell
    }

    func configureDataCell(
        _ cell: TableRayGridCellView,
        gridRow: Int,
        kind: GridRowKind,
        ordinalIdx: Int
    ) {
        switch kind {
        case let .existing(rowIdx):
            configureExistingDataCell(cell, gridRow: gridRow, rowIdx: rowIdx, ordinalIdx: ordinalIdx)
        case let .inserted(insIdx):
            configureInsertedDataCell(cell, gridRow: gridRow, insIdx: insIdx, ordinalIdx: ordinalIdx)
        }
    }

    private func configureExistingDataCell(
        _ cell: TableRayGridCellView,
        gridRow: Int,
        rowIdx: Int,
        ordinalIdx: Int
    ) {
        let rowValues = parent.rows[rowIdx].values
        let baseValue = ordinalIdx < rowValues.count ? rowValues[ordinalIdx] : .null
        let value = parent.editDraft?.effectiveValue(
            rowIndex: rowIdx,
            columnOrdinal: ordinalIdx,
            baseline: baseValue
        ) ?? baseValue
        let badge = parent.editDraft?.badge(rowIndex: rowIdx, columnOrdinal: ordinalIdx)
        let display = TypedValueFormatter.gridDisplay(for: value)
        let font = display.isSentinel
            ? SemanticTokens.gridSentinelNSFont(size: max(11, parent.gridFontSize - 0.5))
            : SemanticTokens.gridCellNSFont(size: parent.gridFontSize)
        let isInteractiveSentinel = if case .unloaded = value { true } else { false }
        let sentinelColor: NSColor = (badge != nil || isInteractiveSentinel)
            ? .secondaryLabelColor
            : .tertiaryLabelColor
        let textColor: NSColor = if badge == .deleted {
            .secondaryLabelColor
        } else {
            display.isSentinel ? sentinelColor : .labelColor
        }
        cell.setDisplayText(
            display.text,
            font: font,
            color: textColor,
            alignment: display.isNumeric ? .right : .left,
            strikethrough: badge == .deleted
        )
        let isEmphasized = tableView?.isGridEmphasized ?? false
        let isSelectedRow = parent.selectedRowIndex == gridRow
        cell.setTopInsertSeparatorVisible(false)
        cell.setRowNumberGutter(false, isSelected: isSelectedRow, isEmphasized: isEmphasized)
        cell.setFocusedCellHighlight(
            isSelectedRow && parent.selectedColumnIndex == ordinalIdx,
            isEmphasized: isEmphasized
        )
        cell.applyDraftBadge(badge, showLeftAccent: true)
        let colName = parent.columns.first(where: { Int($0.ordinal) == ordinalIdx })?.name ?? "列\(ordinalIdx + 1)"
        cell.setAccessibilityLabel(
            AccessibilityHelpers.gridCellDescription(columnName: colName, value: value, draftBadge: badge)
        )
    }

    private func configureInsertedDataCell(
        _ cell: TableRayGridCellView,
        gridRow: Int,
        insIdx: Int,
        ordinalIdx: Int
    ) {
        guard let insRow = parent.editDraft?.insertedRows[insIdx] else { return }
        let ordinal = UInt32(ordinalIdx)
        let isFirstInserted = insIdx == 0 && !parent.rows.isEmpty
        let isMissingHighlighted = parent.editDraft?.highlightedMissingCell
            == CellDraftKey(rowIndex: gridRow, columnOrdinal: ordinalIdx)

        if let value = insRow.cells[ordinal] {
            let display = TypedValueFormatter.gridDisplay(for: value)
            cell.label.stringValue = display.text
            cell.label.font = display.isSentinel
                ? SemanticTokens.gridSentinelNSFont(size: max(11, parent.gridFontSize - 0.5))
                : SemanticTokens.gridCellNSFont(size: parent.gridFontSize)
            cell.label.textColor = display.isSentinel ? .secondaryLabelColor : .labelColor
            cell.label.alignment = display.isNumeric ? .right : .left
            let wasEdited = insRow.explicitlyEditedOrdinals.contains(ordinal)
            cell.applyDraftBadge(wasEdited ? .addedEdited : .added)
        } else {
            cell.label.stringValue = "必填"
            cell.label.font = SemanticTokens.gridSentinelNSFont(size: max(11, parent.gridFontSize - 0.5))
            cell.label.textColor = .systemOrange
            cell.label.alignment = .left
            cell.applyDraftBadge(isMissingHighlighted ? .requiredMissing : .added)
        }

        let isEmphasized = tableView?.isGridEmphasized ?? false
        let isSelectedRow = parent.selectedRowIndex == gridRow
        cell.setTopInsertSeparatorVisible(isFirstInserted)
        cell.setRowNumberGutter(false, isSelected: isSelectedRow, isEmphasized: isEmphasized)
        cell.setFocusedCellHighlight(
            isSelectedRow && parent.selectedColumnIndex == ordinalIdx,
            isEmphasized: isEmphasized
        )
    }

    func makeRowNumberCell(
        in tableView: NSTableView,
        gridRow: Int,
        kind: GridRowKind
    ) -> TableRayGridCellView {
        let cellId = NSUserInterfaceItemIdentifier("TableRayRowNumberCell")
        let cell = (tableView.makeView(withIdentifier: cellId, owner: nil) as? TableRayGridCellView)
            ?? {
                let view = TableRayGridCellView()
                view.identifier = cellId
                view.label.font = SemanticTokens.gridRowNumberNSFont
                view.label.alignment = .right
                return view
            }()

        configureRowNumberCell(cell, gridRow: gridRow, kind: kind)
        return cell
    }

    func configureRowNumberCell(
        _ cell: TableRayGridCellView,
        gridRow: Int,
        kind: GridRowKind
    ) {
        let isEmphasized = tableView?.isGridEmphasized ?? false
        let isSelectedRow = parent.selectedRowIndex == gridRow
        switch kind {
        case let .existing(rowIdx):
            let rowNum = String(parent.pageOffset + UInt64(rowIdx) + 1)
            let isDeleted = parent.editDraft?.deletedRowIndices.contains(rowIdx) ?? false
            let isConflict = (parent.editDraft?.conflictDeletedRows.contains(rowIdx) ?? false)
                || (parent.editDraft?.conflictCells.contains { $0.rowIndex == rowIdx } ?? false)
            let isModified = parent.editDraft?.updatedCells.keys.contains { $0.rowIndex == rowIdx } ?? false
            var stateNote = ""
            if isConflict {
                cell.label.stringValue = "! \(rowNum)"
                cell.label.textColor = .systemOrange
                cell.applyDraftBadge(.conflict)
                stateNote = "（存在冲突）"
            } else if isDeleted {
                cell.label.stringValue = "− \(rowNum)"
                cell.label.textColor = .systemRed
                cell.applyDraftBadge(.deleted)
                stateNote = "（待删除）"
            } else if isModified {
                cell.label.stringValue = "• \(rowNum)"
                cell.label.textColor = .systemBlue
                cell.applyDraftBadge(.modified)
                stateNote = "（已修改）"
            } else {
                cell.label.stringValue = rowNum
                cell.label.textColor = .tertiaryLabelColor
                cell.applyDraftBadge(nil)
            }
            cell.setTopInsertSeparatorVisible(false)
            cell.setFocusedCellHighlight(false, isEmphasized: isEmphasized)
            cell.setRowNumberGutter(true, isSelected: isSelectedRow, isEmphasized: isEmphasized)
            cell.setAccessibilityLabel("第 \(rowNum) 行\(stateNote)")
        case let .inserted(insIdx):
            cell.label.stringValue = "+\(insIdx + 1)"
            cell.label.textColor = .systemGreen
            cell.applyDraftBadge(.addedEdited)
            cell.setTopInsertSeparatorVisible(insIdx == 0 && !parent.rows.isEmpty)
            cell.setFocusedCellHighlight(false, isEmphasized: isEmphasized)
            cell.setRowNumberGutter(true, isSelected: isSelectedRow, isEmphasized: isEmphasized)
            cell.setAccessibilityLabel("待新增第 \(insIdx + 1) 行")
        }
    }
}
