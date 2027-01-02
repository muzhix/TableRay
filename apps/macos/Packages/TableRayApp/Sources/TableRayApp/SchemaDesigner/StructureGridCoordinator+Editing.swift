import AppKit

/// Cell-level inline editing (`NSTextField`, `NSComboBox`, native `NSMenu`) and keyboard navigation
/// for `StructureGridCoordinator` (commit-granularity undo fixing A4).
extension StructureGridCoordinator: NSTextFieldDelegate, NSComboBoxDelegate {
    func handleCellClick(row: Int, tableCol: Int, pointInCell: NSPoint) {
        let wasFocused = parent.selectedRowIndex == row && parent.selectedColumnIndex == tableCol
        finishAllActiveEdits(commit: true)
        guard row >= 0, row < rows.count else { return }
        let targetCol = max(1, tableCol)
        parent.onSelectCell(row, targetCol)

        guard parent.canEdit, let colId = columnId(for: tableCol) else { return }
        let cell = tableView?.view(atColumn: tableCol, row: row, makeIfNecessary: false) as? TableRayGridCellView
        let hitChevron = cell?.isPickerChevronHit(at: pointInCell) ?? false

        if colId == .dataType, hitChevron, !isRowDropped(row) {
            openDataTypePresetsMenu(row: row)
        } else if isEnumPickerColumn(colId, row: row), hitChevron || wasFocused {
            openEnumMenu(row: row, column: colId)
        }
    }

    func handleSpaceKey() {
        guard parent.canEdit,
              let row = parent.selectedRowIndex,
              row >= 0, row < rows.count,
              !isRowDropped(row),
              let colId = columnId(for: parent.selectedColumnIndex)
        else {
            parent.onSpacePressed()
            return
        }
        switch colId {
        case .notNull:
            toggleNotNull(row: row)
        case .dataType:
            openDataTypePresetsMenu(row: row)
        case .extra where isEnumPickerColumn(.extra, row: row):
            openEnumMenu(row: row, column: .extra)
        default:
            parent.onSpacePressed()
        }
    }

    func handleEscapeKey() {
        if activeTextEdit != nil || activeComboEdit != nil {
            finishAllActiveEdits(commit: false)
        } else {
            parent.onEscapePressed()
        }
    }

    func beginEditForCell(row: Int, tableCol: Int, initialTypedText: String?) {
        finishAllActiveEdits(commit: true)
        guard parent.canEdit,
              row >= 0, row < rows.count,
              !isRowDropped(row),
              let colId = columnId(for: tableCol),
              colId != .rowNumber
        else { return }

        if colId == .notNull {
            if initialTypedText == nil { toggleNotNull(row: row) }
            return
        }
        if isEnumPickerColumn(colId, row: row) {
            if initialTypedText == nil { openEnumMenu(row: row, column: colId) }
            return
        }
        if colId == .dataType {
            beginDataTypeComboEdit(row: row, initialTypedText: initialTypedText)
            return
        }
        if colId == .name || colId == .defaultValue || colId == .comment {
            beginTextCellEdit(row: row, column: colId, initialTypedText: initialTypedText)
        }
    }

    func moveFocusHorizontally(delta: Int, beginEdit: Bool) {
        guard !rows.isEmpty else { return }
        var row = parent.selectedRowIndex ?? 0
        var col = max(1, parent.selectedColumnIndex)
        let maxCol = StructureGridColumnId.allCases.count - 1

        col += delta
        if col > maxCol {
            col = 1
            row = min(rows.count - 1, row + 1)
        } else if col < 1 {
            col = maxCol
            row = max(0, row - 1)
        }
        parent.onSelectCell(row, col)
        tableView?.scrollRowToVisible(row)
        tableView?.scrollColumnToVisible(col)
        if beginEdit {
            beginEditForCell(row: row, tableCol: col, initialTypedText: nil)
        }
    }

    private func isRowDropped(_ row: Int) -> Bool {
        guard row >= 0, row < rows.count else { return false }
        if case let .existing(col) = rows[row] {
            return parent.draft.dropColumns.contains(col.name)
        }
        return false
    }

    private func isEnumPickerColumn(_ colId: StructureGridColumnId, row: Int) -> Bool {
        guard row >= 0, row < rows.count else { return false }
        if case .added = rows[row] {
            return colId == .extra
        }
        return false
    }

    private func toggleNotNull(row: Int) {
        guard row >= 0, row < rows.count else { return }
        switch rows[row] {
        case let .existing(col):
            guard !col.isPrimaryKey else { return }
            let alter = parent.draft.alterColumns.first { $0.originalName == col.name }
            let curNullable = alter?.nullable ?? col.nullable
            commitNullable(row: row, nullable: !curNullable)
        case let .added(addCol):
            commitNullable(row: row, nullable: !addCol.nullable)
        }
    }

    private func beginTextCellEdit(row: Int, column: StructureGridColumnId, initialTypedText: String?) {
        let tableCol = columnIndex(for: column)
        guard let tableView else { return }
        tableView.scrollRowToVisible(row)
        tableView.scrollColumnToVisible(tableCol)
        guard let cell = tableView.view(atColumn: tableCol, row: row, makeIfNecessary: true) as? TableRayGridCellView
        else { return }

        let current = currentEditableText(row: rows[row], column: column)
        let font = column == .comment ? NSFont.systemFont(ofSize: 12) : SemanticTokens.gridCellNSFont(size: 12)
        activeTextEdit = ActiveTextEdit(row: row, column: column, cellView: cell)
        cell.beginInlineEdit(
            initialText: initialTypedText ?? current,
            placeholder: placeholderText(for: column),
            font: font,
            delegate: self
        )
        tableView.window?.makeFirstResponder(cell.label)
        if let editor = cell.label.currentEditor() as? NSTextView {
            if let initialTypedText {
                editor.setSelectedRange(NSRange(location: initialTypedText.utf16.count, length: 0))
            } else {
                editor.selectAll(nil)
            }
        }
    }

    private func beginDataTypeComboEdit(row: Int, initialTypedText: String?) {
        let tableCol = columnIndex(for: .dataType)
        guard let tableView else { return }
        tableView.scrollRowToVisible(row)
        tableView.scrollColumnToVisible(tableCol)
        guard let cell = tableView.view(atColumn: tableCol, row: row, makeIfNecessary: true) as? TableRayGridCellView
        else { return }

        let current = currentEditableText(row: rows[row], column: .dataType)
        let combo = cell.beginComboBoxEdit(
            initialText: initialTypedText ?? current,
            presets: SchemaDataTypePresets.presets(for: parent.snapshot.engineKind),
            placeholder: "数据类型",
            font: SemanticTokens.gridCellNSFont(size: 12),
            delegate: self
        )
        activeComboEdit = ActiveComboEdit(row: row, cellView: cell, comboBox: combo)
        tableView.window?.makeFirstResponder(combo)
        if let editor = combo.currentEditor() as? NSTextView {
            if let initialTypedText {
                editor.setSelectedRange(NSRange(location: initialTypedText.utf16.count, length: 0))
            } else {
                editor.selectAll(nil)
            }
        }
    }

    func finishAllActiveEdits(commit: Bool) {
        finishTextEdit(commit: commit)
        finishComboEdit(commit: commit)
    }

    private func finishTextEdit(commit: Bool) {
        guard let session = activeTextEdit, !session.isFinalized else { return }
        session.isFinalized = true
        activeTextEdit = nil

        let editorText = (session.cellView?.label.currentEditor() as? NSTextView)?.string
        let text = editorText ?? session.cellView?.label.stringValue ?? ""
        if let tableView { tableView.window?.makeFirstResponder(tableView) }
        session.cellView?.endInlineEdit()

        if commit, session.row >= 0, session.row < rows.count {
            commitTextValue(text, row: rows[session.row], column: session.column)
        }
        reloadRow(session.row)
    }

    private func finishComboEdit(commit: Bool) {
        guard let session = activeComboEdit, !session.isFinalized else { return }
        session.isFinalized = true
        activeComboEdit = nil

        let editorText = (session.comboBox?.currentEditor() as? NSTextView)?.string
        let text = (editorText ?? session.comboBox?.stringValue ?? "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        if let tableView { tableView.window?.makeFirstResponder(tableView) }
        session.cellView?.endComboBoxEdit()

        if commit, !text.isEmpty, session.row >= 0, session.row < rows.count {
            commitTextValue(text, row: rows[session.row], column: .dataType)
        }
        reloadRow(session.row)
    }

    private func commitTextValue(_ rawText: String, row: StructureGridRowModel, column: StructureGridColumnId) {
        guard rawText != currentEditableText(row: row, column: column) else { return }
        switch row {
        case let .existing(col):
            commitExistingText(rawText, col: col, column: column)
        case let .added(addCol):
            commitAddedText(rawText, addCol: addCol, column: column)
        }
    }

    private func commitExistingText(_ rawText: String, col: AppColumnSchemaSpec, column: StructureGridColumnId) {
        let dialect = parent.snapshot.engineKind
        let trimmed = rawText.trimmingCharacters(in: .whitespacesAndNewlines)
        parent.onMutateDraft { draft in
            SchemaDraftHelpers.applyColumnAlter(in: &draft, original: col) { alter in
                switch column {
                case .name where !trimmed.isEmpty: alter.newName = trimmed
                case .dataType where !trimmed.isEmpty: alter.dataType = trimmed
                case .defaultValue: alter.defaultValue = SchemaDraftHelpers.parseDefaultValue(rawText, dialect: dialect)
                case .comment: alter.comment = rawText.isEmpty ? nil : rawText
                default: break
                }
            }
        }
    }

    private func commitAddedText(_ rawText: String, addCol: AppDraftAddColumn, column: StructureGridColumnId) {
        let dialect = parent.snapshot.engineKind
        let trimmed = rawText.trimmingCharacters(in: .whitespacesAndNewlines)
        parent.onMutateDraft { draft in
            guard let idx = draft.addColumns.firstIndex(where: { $0.id == addCol.id }) else { return }
            switch column {
            case .name: draft.addColumns[idx].name = trimmed
            case .dataType where !trimmed.isEmpty: draft.addColumns[idx].dataType = trimmed
            case .defaultValue:
                draft.addColumns[idx].defaultValue = SchemaDraftHelpers.parseDefaultValue(rawText, dialect: dialect)
            case .comment: draft.addColumns[idx].comment = rawText.isEmpty ? nil : rawText
            default: break
            }
        }
    }

    private func openDataTypePresetsMenu(row: Int) {
        let tableCol = columnIndex(for: .dataType)
        guard let tableView,
              let cell = tableView.view(atColumn: tableCol, row: row, makeIfNecessary: true) as? TableRayGridCellView
        else { return }

        let current = currentEditableText(row: rows[row], column: .dataType).lowercased()
        let menu = NSMenu()
        menu.minimumWidth = max(cell.bounds.width, 150)
        for preset in SchemaDataTypePresets.presets(for: parent.snapshot.engineKind) {
            let item = addMenuItem(to: menu, title: preset) { [weak self] in
                guard let self, row >= 0, row < rows.count else { return }
                commitTextValue(preset, row: rows[row], column: .dataType)
            }
            if preset.lowercased() == current {
                item.state = .on
            }
        }
        menu.addItem(.separator())
        addMenuItem(to: menu, title: "自定义类型或精度…") { [weak self] in
            self?.beginDataTypeComboEdit(row: row, initialTypedText: nil)
        }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: cell.bounds.height + 2), in: cell)
    }

    private func openEnumMenu(row: Int, column: StructureGridColumnId) {
        let tableCol = columnIndex(for: column)
        guard let tableView,
              let cell = tableView.view(atColumn: tableCol, row: row, makeIfNecessary: true) as? TableRayGridCellView
        else { return }

        let menu = NSMenu()
        menu.minimumWidth = max(cell.bounds.width, 120)

        if column == .extra {
            let onTitle = parent.snapshot.engineKind == .mysql ? "auto_increment" : "IDENTITY (BY DEFAULT)"
            addMenuItem(to: menu, title: "无附加属性") { [weak self] in
                self?.commitAddedAutoIncrement(row: row, enabled: false)
            }
            addMenuItem(to: menu, title: onTitle) { [weak self] in
                self?.commitAddedAutoIncrement(row: row, enabled: true)
            }
            menu.popUp(positioning: nil, at: NSPoint(x: 0, y: cell.bounds.height + 2), in: cell)
        }
    }

    func commitNullable(row: Int, nullable: Bool) {
        guard row >= 0, row < rows.count else { return }
        switch rows[row] {
        case let .existing(col):
            guard !col.isPrimaryKey else { return }
            parent.onMutateDraft { draft in
                SchemaDraftHelpers.applyColumnAlter(in: &draft, original: col) { $0.nullable = nullable }
            }
        case let .added(addCol):
            parent.onMutateDraft { draft in
                guard let idx = draft.addColumns.firstIndex(where: { $0.id == addCol.id }) else { return }
                draft.addColumns[idx].nullable = nullable
            }
        }
    }

    private func commitAddedAutoIncrement(row: Int, enabled: Bool) {
        guard row >= 0, row < rows.count, case let .added(addCol) = rows[row] else { return }
        parent.onMutateDraft { draft in
            guard let idx = draft.addColumns.firstIndex(where: { $0.id == addCol.id }) else { return }
            draft.addColumns[idx].autoIncrementOrIdentity = enabled
            if enabled { draft.addColumns[idx].nullable = false }
        }
    }

    func controlTextDidEndEditing(_ notification: Notification) {
        if activeComboEdit != nil {
            finishComboEdit(commit: true)
            return
        }
        guard activeTextEdit != nil else { return }
        let rawMove = notification.userInfo?["NSTextMovement"] as? Int
        let move = rawMove.flatMap(NSTextMovement.init(rawValue:))
        if move == .tab || move == .backtab {
            let delta = move == .backtab ? -1 : 1
            finishTextEdit(commit: true)
            DispatchQueue.main.async { [weak self] in self?.moveFocusHorizontally(delta: delta, beginEdit: true) }
        } else {
            finishTextEdit(commit: true)
        }
    }

    func comboBoxSelectionDidChange(_ notification: Notification) {
        guard let combo = notification.object as? NSComboBox,
              combo.indexOfSelectedItem >= 0,
              let selected = combo.itemObjectValue(at: combo.indexOfSelectedItem) as? String
        else { return }
        combo.stringValue = selected
    }

    func control(_: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if textView.hasMarkedText() { return false }
        if commandSelector == #selector(NSResponder.insertNewline(_:)) {
            finishAllActiveEdits(commit: true)
            return true
        }
        if commandSelector == #selector(NSResponder.cancelOperation(_:)) {
            finishAllActiveEdits(commit: false)
            return true
        }
        if commandSelector == #selector(NSResponder.insertTab(_:)) {
            finishAllActiveEdits(commit: true)
            DispatchQueue.main.async { [weak self] in self?.moveFocusHorizontally(delta: 1, beginEdit: true) }
            return true
        }
        if commandSelector == #selector(NSResponder.insertBacktab(_:)) {
            finishAllActiveEdits(commit: true)
            DispatchQueue.main.async { [weak self] in self?.moveFocusHorizontally(delta: -1, beginEdit: true) }
            return true
        }
        return false
    }
}
