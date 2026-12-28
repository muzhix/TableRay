import AppKit

/// Inline editing lifecycle and keyboard column navigation for `GridTableViewRepresentable.Coordinator`.
extension GridTableViewRepresentable.Coordinator: NSTextFieldDelegate {
    func startEditingCell(
        gridRow: Int,
        columnOrdinal: Int,
        forceSheet: Bool,
        initialTypedText: String?
    ) {
        guard let kind = rowKind(for: gridRow) else { return }
        finishActiveInlineEdit(commit: true)

        guard !forceSheet,
              parent.onCommitInlineValue != nil,
              let colInfo = columnEditInfo(forOrdinal: columnOrdinal)
        else {
            parent.onEditCell?(gridRow, columnOrdinal)
            return
        }

        let isInsert = if case .inserted = kind { true } else { false }
        let currentValue = currentCellValue(kind: kind, columnOrdinal: columnOrdinal)
        guard GridInlineEditHelper.canInlineEdit(
            columnInfo: colInfo,
            isInsertRow: isInsert,
            currentValue: currentValue
        ) else {
            if initialTypedText == nil {
                parent.onEditCell?(gridRow, columnOrdinal)
            }
            return
        }

        guard let tableView,
              let tableColIdx = tableColumnIndex(forDataOrdinal: columnOrdinal)
        else { return }
        tableView.scrollRowToVisible(gridRow)
        tableView.scrollColumnToVisible(tableColIdx)

        guard let cell = tableView.view(atColumn: tableColIdx, row: gridRow, makeIfNecessary: true)
            as? TableRayGridCellView
        else { return }

        let initialState = GridInlineEditHelper.initialEditorState(for: currentValue, columnInfo: colInfo)
        let session = InlineEditSession(
            gridRow: gridRow,
            columnOrdinal: columnOrdinal,
            isInsertRow: isInsert,
            columnInfo: colInfo,
            originalValue: currentValue,
            cellView: cell,
            didModify: initialTypedText != nil
        )
        activateInlineEditor(
            session: session,
            startText: initialTypedText ?? initialState.text,
            placeholder: initialState.placeholder
        )
    }

    private func activateInlineEditor(
        session: InlineEditSession,
        startText: String,
        placeholder: String
    ) {
        guard let cell = session.cellView else { return }
        activeInlineSession = session
        cell.beginInlineEdit(
            initialText: startText,
            placeholder: placeholder,
            font: SemanticTokens.gridCellNSFont(size: parent.gridFontSize),
            delegate: self
        )
        tableView?.window?.makeFirstResponder(cell.label)

        if let editor = cell.label.currentEditor() as? NSTextView {
            if session.didModify {
                editor.setSelectedRange(NSRange(location: startText.utf16.count, length: 0))
            } else {
                editor.selectAll(nil)
            }
        }
    }

    func finishActiveInlineEdit(commit: Bool) {
        guard let session = activeInlineSession, !session.isFinalized else { return }
        session.isFinalized = true
        activeInlineSession = nil

        let editorText = (session.cellView?.label.currentEditor() as? NSTextView)?.string
        let activeText = editorText ?? session.cellView?.label.stringValue ?? ""
        if let tableView {
            tableView.window?.makeFirstResponder(tableView)
        }
        session.cellView?.endInlineEdit()

        if commit {
            let resolved = GridInlineEditHelper.resolveCommittedValue(
                text: activeText,
                didModify: session.didModify,
                isInsertRow: session.isInsertRow,
                columnInfo: session.columnInfo,
                originalValue: session.originalValue
            )
            if resolved.changed {
                parent.onCommitInlineValue?(session.gridRow, session.columnOrdinal, resolved.value)
            }
        }

        if let tableView, session.gridRow < tableView.numberOfRows {
            let rowSet = IndexSet(integer: session.gridRow)
            let colSet = IndexSet(integersIn: 0 ..< tableView.numberOfColumns)
            tableView.reloadData(forRowIndexes: rowSet, columnIndexes: colSet)
        }
    }

    public func controlTextDidChange(_: Notification) {
        activeInlineSession?.didModify = true
    }

    public func controlTextDidEndEditing(_ notification: Notification) {
        guard activeInlineSession != nil else { return }
        if let tabDelta = tabDeltaForEndEditing(notification: notification) {
            stepInlineEditOnTab(delta: tabDelta)
        } else {
            finishActiveInlineEdit(commit: true)
        }
    }

    private func tabDeltaForEndEditing(notification: Notification) -> Int? {
        let rawMovement = notification.userInfo?["NSTextMovement"] as? Int
        let movement = rawMovement.flatMap(NSTextMovement.init(rawValue:))
        if movement == .tab {
            return 1
        }
        if movement == .backtab {
            return -1
        }
        // When NSWindow intercepts Tab for key-view-loop navigation before `doCommandBy:`,
        // `NSTextMovement` is `.other`, while `window.currentEvent` is the live Tab keyDown.
        guard let event = tableView?.window?.currentEvent ?? NSApp.currentEvent, event.type == .keyDown,
              event.keyCode == 48 else { return nil }
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let disallowed: NSEvent.ModifierFlags = [.command, .control, .option]
        guard flags.isDisjoint(with: disallowed) else { return nil }
        return flags.contains(.shift) ? -1 : 1
    }

    public func control(
        _: NSControl,
        textView: NSTextView,
        doCommandBy commandSelector: Selector
    ) -> Bool {
        if textView.hasMarkedText() {
            return false
        }
        if commandSelector == #selector(NSResponder.insertNewline(_:)) {
            finishActiveInlineEdit(commit: true)
            return true
        }
        if commandSelector == #selector(NSResponder.cancelOperation(_:)) {
            finishActiveInlineEdit(commit: false)
            return true
        }
        if commandSelector == #selector(NSResponder.insertTab(_:)) {
            stepInlineEditOnTab(delta: 1)
            return true
        }
        if commandSelector == #selector(NSResponder.insertBacktab(_:)) {
            stepInlineEditOnTab(delta: -1)
            return true
        }
        return false
    }

    private func stepInlineEditOnTab(delta: Int) {
        let fromRow = activeInlineSession?.gridRow ?? (parent.selectedRowIndex ?? 0)
        let fromOrdinal = activeInlineSession?.columnOrdinal ?? parent.selectedColumnIndex
        finishActiveInlineEdit(commit: true)
        // Defer attaching the window's shared field editor to the next cell until the current
        // `doCommandBy:` / `textDidEndEditing:` stack unwinds cleanly.
        DispatchQueue.main.async { [weak self] in
            self?.moveColumnFocus(
                fromRow: fromRow,
                fromOrdinal: fromOrdinal,
                delta: delta,
                beginInlineEdit: true
            )
        }
    }

    func moveColumnFocus(fromRow: Int, fromOrdinal: Int, delta: Int, beginInlineEdit: Bool) {
        guard !visibleDataColumns.isEmpty, totalRowCount > 0 else { return }
        var row = min(max(fromRow, 0), totalRowCount - 1)
        var visCol = visibleDataColumns.firstIndex { Int($0.ordinal) == fromOrdinal } ?? 0

        let maxSteps = visibleDataColumns.count * max(totalRowCount, 1)
        for _ in 0 ..< maxSteps {
            visCol += delta
            if visCol >= visibleDataColumns.count {
                visCol = 0
                if row + 1 < totalRowCount {
                    row += 1
                } else {
                    return
                }
            } else if visCol < 0 {
                visCol = visibleDataColumns.count - 1
                if row > 0 {
                    row -= 1
                } else {
                    return
                }
            }

            let targetOrdinal = Int(visibleDataColumns[visCol].ordinal)
            let isGenerated = columnEditInfo(forOrdinal: targetOrdinal)?.isGenerated == true
            if beginInlineEdit, isGenerated {
                continue
            }

            parent.onSelectCell(row, targetOrdinal)
            if let tableView, tableView.selectedRow != row {
                isProgrammaticSelection = true
                tableView.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
                isProgrammaticSelection = false
            }
            tableView?.scrollRowToVisible(row)
            if let tableColIdx = tableColumnIndex(forDataOrdinal: targetOrdinal) {
                tableView?.scrollColumnToVisible(tableColIdx)
            }
            if beginInlineEdit {
                startEditingCell(
                    gridRow: row,
                    columnOrdinal: targetOrdinal,
                    forceSheet: false,
                    initialTypedText: nil
                )
            }
            return
        }
    }

    func columnEditInfo(forOrdinal ordinal: Int) -> AppColumnEditInfo? {
        parent.editCapability?.columns.first { Int($0.meta.ordinal) == ordinal }
    }

    func currentCellValue(kind: GridRowKind, columnOrdinal: Int) -> AppTypedValue? {
        switch kind {
        case let .existing(rowIdx):
            let rowValues = parent.rows[rowIdx].values
            let base = columnOrdinal < rowValues.count ? rowValues[columnOrdinal] : .null
            return parent.editDraft?.effectiveValue(
                rowIndex: rowIdx,
                columnOrdinal: columnOrdinal,
                baseline: base
            ) ?? base
        case let .inserted(insIdx):
            return parent.editDraft?.insertedRows[insIdx].cells[UInt32(columnOrdinal)]
        }
    }

    func triggerDeleteSelectedRow() {
        guard let row = parent.selectedRowIndex, let kind = rowKind(for: row) else { return }
        switch kind {
        case let .existing(rowIdx):
            parent.onToggleDeleteRow?(rowIdx)
        case let .inserted(insIdx):
            parent.onRemoveInsertedRow?(insIdx)
        }
    }

    func triggerCopyCurrentCell() {
        guard let row = parent.selectedRowIndex, let kind = rowKind(for: row) else { return }
        copyCell(gridRow: row, kind: kind, ordinal: parent.selectedColumnIndex)
    }

    func copyCell(gridRow _: Int, kind: GridRowKind, ordinal: Int) {
        switch kind {
        case let .existing(rowIdx):
            if let onCopyCell = parent.onCopyCell {
                onCopyCell(rowIdx, ordinal)
            } else if ordinal < parent.rows[rowIdx].values.count {
                let raw = LosslessClipboardFormatter.rawCopyString(for: parent.rows[rowIdx].values[ordinal])
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(raw, forType: .string)
            }
        case let .inserted(insIdx):
            let val = parent.editDraft?.insertedRows[insIdx].cells[UInt32(ordinal)]
            let raw = val.map { LosslessClipboardFormatter.rawCopyString(for: $0) } ?? ""
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(raw, forType: .string)
        }
    }
}
