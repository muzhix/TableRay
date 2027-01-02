import AppKit
import SwiftUI

/// Cell-level inline editing, native `NSMenu` pickers, cell-anchored `IndexColumnsPickerPopover`,
/// and context menu for `IndexGridCoordinator`.
extension IndexGridCoordinator: NSTextFieldDelegate {
    func handleCellClick(row: Int, tableCol: Int, pointInCell: NSPoint) {
        let wasFocused = parent.selectedRowIndex == row && parent.selectedColumnIndex == tableCol
        finishActiveTextEdit(commit: true)
        guard row >= 0, row < rows.count else { return }
        parent.onSelectCell(row, max(1, tableCol))

        guard parent.canEdit, let colId = columnId(for: tableCol) else { return }
        let cell = tableView?.view(atColumn: tableCol, row: row, makeIfNecessary: false) as? TableRayGridCellView
        let hitChevron = cell?.isPickerChevronHit(at: pointInCell) ?? false
        guard hitChevron || wasFocused else { return }

        if case let .added(addIdx) = rows[row] {
            if colId == .columns {
                openColumnsPopover(row: row, addIdx: addIdx)
            } else if isAddedEnumColumn(colId) {
                openEnumMenu(row: row, column: colId, addIdx: addIdx)
            }
        }
    }

    func handleSpaceKey() {
        guard parent.canEdit,
              let row = parent.selectedRowIndex,
              row >= 0, row < rows.count,
              let colId = columnId(for: parent.selectedColumnIndex),
              case let .added(addIdx) = rows[row]
        else {
            parent.onSpacePressed()
            return
        }
        if colId == .columns {
            openColumnsPopover(row: row, addIdx: addIdx)
        } else if isAddedEnumColumn(colId) {
            openEnumMenu(row: row, column: colId, addIdx: addIdx)
        } else {
            parent.onSpacePressed()
        }
    }

    func handleEscapeKey() {
        if let pop = activeColumnsPopover, pop.isShown {
            pop.close()
            activeColumnsPopover = nil
        } else if activeTextEdit != nil {
            finishActiveTextEdit(commit: false)
        } else {
            parent.onEscapePressed()
        }
    }

    func beginEditForCell(row: Int, tableCol: Int, initialTypedText: String?) {
        finishActiveTextEdit(commit: true)
        guard parent.canEdit,
              row >= 0, row < rows.count,
              let colId = columnId(for: tableCol),
              colId != .rowNumber
        else { return }

        switch rows[row] {
        case let .existing(idx):
            guard idx.kind != .primary, !parent.draft.dropIndexes.contains(idx.name) else { return }
            beginReplacingExistingIndex(idx: idx, targetCol: tableCol)
        case let .added(addIdx):
            if colId == .columns {
                if initialTypedText == nil { openColumnsPopover(row: row, addIdx: addIdx) }
            } else if isAddedEnumColumn(colId) {
                if initialTypedText == nil { openEnumMenu(row: row, column: colId, addIdx: addIdx) }
            } else if colId == .name || colId == .comment {
                beginTextCellEdit(row: row, column: colId, addIdx: addIdx, initialTypedText: initialTypedText)
            }
        }
    }

    func moveFocusHorizontally(delta: Int, beginEdit: Bool) {
        guard !rows.isEmpty else { return }
        var row = parent.selectedRowIndex ?? 0
        var col = max(1, parent.selectedColumnIndex)
        let maxCol = IndexGridColumnId.allCases.count - 1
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

    func copyFocusedCellText() {
        guard let row = parent.selectedRowIndex, row >= 0, row < rows.count else { return }
        let text: String = switch rows[row] {
        case let .existing(idx): idx.name
        case let .added(addIdx): addIdx.name
        }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    private func isAddedEnumColumn(_ colId: IndexGridColumnId) -> Bool {
        if colId == .kind || colId == .method { return true }
        if colId == .status, parent.snapshot.engineKind == .postgres { return true }
        return false
    }

    private func beginReplacingExistingIndex(idx: AppIndexSchemaSpec, targetCol: Int) {
        parent.onMutateDraft { draft in
            _ = SchemaDraftHelpers.beginReplacingExistingIndex(in: &draft, index: idx)
        }
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            let lastRow = max(0, rows.count - 1)
            parent.onSelectCell(lastRow, targetCol)
            beginEditForCell(row: lastRow, tableCol: targetCol, initialTypedText: nil)
        }
    }

    private func availableColumnsForIndex() -> [String] {
        let existing = parent.snapshot.columns
            .filter { !parent.draft.dropColumns.contains($0.name) }
            .map { col in
                parent.draft.alterColumns.first { $0.originalName == col.name }?.newName ?? col.name
            }
        let added = parent.draft.addColumns
            .map { $0.name.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        return existing + added
    }

    private func openColumnsPopover(row: Int, addIdx: AppDraftAddIndex) {
        activeColumnsPopover?.close()
        let tableCol = columnIndex(for: .columns)
        guard let tableView,
              let cell = tableView.view(atColumn: tableCol, row: row, makeIfNecessary: true)
        else { return }

        let popover = NSPopover()
        popover.behavior = .transient
        let rootView = IndexColumnsPickerPopover(
            dialect: parent.snapshot.engineKind,
            tableName: parent.snapshot.identity.objectName,
            availableColumns: availableColumnsForIndex(),
            initialKeyParts: addIdx.keyParts,
            initialIndexName: addIdx.name,
            isUnique: addIdx.kind == .unique,
            onCommit: { [weak self, weak popover] parts, updatedName in
                popover?.close()
                self?.activeColumnsPopover = nil
                self?.parent.onMutateDraft { draft in
                    guard let idx = draft.addIndexes.firstIndex(where: { $0.id == addIdx.id }) else { return }
                    draft.addIndexes[idx].keyParts = parts
                    draft.addIndexes[idx].name = updatedName
                }
            },
            onCancel: { [weak self, weak popover] in
                popover?.close()
                self?.activeColumnsPopover = nil
            }
        )
        popover.contentViewController = NSHostingController(rootView: rootView)
        popover.show(relativeTo: cell.bounds, of: cell, preferredEdge: .maxY)
        activeColumnsPopover = popover
    }

    private func beginTextCellEdit(
        row: Int,
        column: IndexGridColumnId,
        addIdx: AppDraftAddIndex,
        initialTypedText: String?
    ) {
        let tableCol = columnIndex(for: column)
        guard let tableView else { return }
        tableView.scrollRowToVisible(row)
        tableView.scrollColumnToVisible(tableCol)
        guard let cell = tableView.view(atColumn: tableCol, row: row, makeIfNecessary: true) as? TableRayGridCellView
        else { return }

        let current = column == .name ? addIdx.name : (addIdx.comment ?? "")
        let placeholder = column == .name ? "索引名 (如 idx_...)" : "索引注释"
        let font = column == .comment ? NSFont.systemFont(ofSize: 12) : SemanticTokens.gridCellNSFont(size: 12)
        activeTextEdit = ActiveTextEdit(row: row, column: column, cellView: cell)
        cell.beginInlineEdit(
            initialText: initialTypedText ?? current,
            placeholder: placeholder,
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

    func finishActiveTextEdit(commit: Bool) {
        guard let session = activeTextEdit, !session.isFinalized else { return }
        session.isFinalized = true
        activeTextEdit = nil

        let editorText = (session.cellView?.label.currentEditor() as? NSTextView)?.string
        let text = editorText ?? session.cellView?.label.stringValue ?? ""
        if let tableView { tableView.window?.makeFirstResponder(tableView) }
        session.cellView?.endInlineEdit()

        if commit, session.row >= 0, session.row < rows.count, case let .added(addIdx) = rows[session.row] {
            let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
            parent.onMutateDraft { draft in
                guard let idx = draft.addIndexes.firstIndex(where: { $0.id == addIdx.id }) else { return }
                if session.column == .name {
                    draft.addIndexes[idx].name = trimmed
                } else if session.column == .comment {
                    draft.addIndexes[idx].comment = text.isEmpty ? nil : text
                }
            }
        }
        reloadRow(session.row)
    }

    private func openEnumMenu(row: Int, column: IndexGridColumnId, addIdx: AppDraftAddIndex) {
        let tableCol = columnIndex(for: column)
        guard let tableView,
              let cell = tableView.view(atColumn: tableCol, row: row, makeIfNecessary: true) as? TableRayGridCellView
        else { return }

        let menu = NSMenu()
        menu.minimumWidth = max(cell.bounds.width, 100)
        switch column {
        case .kind:
            let kinds: [AppIndexKind] = parent.snapshot.engineKind == .mysql
                ? [.regular, .unique, .fulltext]
                : [.regular, .unique]
            for kind in kinds {
                addMenuItem(to: menu, title: kind.rawValue) { [weak self] in
                    self?.updateAddedIndex(id: addIdx.id) { $0.kind = kind }
                }
            }
        case .method:
            let methods = parent.snapshot.engineKind == .mysql
                ? ["BTREE", "HASH"]
                : ["btree", "hash", "gin", "gist", "brin"]
            for method in methods {
                addMenuItem(to: menu, title: method.uppercased()) { [weak self] in
                    self?.updateAddedIndex(id: addIdx.id) { $0.method = method }
                }
            }
        case .status:
            addMenuItem(to: menu, title: "常规 (事务内)") { [weak self] in
                self?.updateAddedIndex(id: addIdx.id) { $0.concurrently = false }
            }
            addMenuItem(to: menu, title: "CONCURRENTLY (非事务 · PlanOnly)") { [weak self] in
                self?.updateAddedIndex(id: addIdx.id) { $0.concurrently = true }
            }
        default:
            return
        }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: cell.bounds.height + 2), in: cell)
    }

    private func updateAddedIndex(id: UUID, mutate: @escaping (inout AppDraftAddIndex) -> Void) {
        parent.onMutateDraft { draft in
            guard let idx = draft.addIndexes.firstIndex(where: { $0.id == id }) else { return }
            mutate(&draft.addIndexes[idx])
        }
    }

    func controlTextDidEndEditing(_ notification: Notification) {
        guard activeTextEdit != nil else { return }
        let rawMove = notification.userInfo?["NSTextMovement"] as? Int
        let move = rawMove.flatMap(NSTextMovement.init(rawValue:))
        if move == .tab || move == .backtab {
            let delta = move == .backtab ? -1 : 1
            finishActiveTextEdit(commit: true)
            DispatchQueue.main.async { [weak self] in
                self?.moveFocusHorizontally(delta: delta, beginEdit: true)
            }
        } else {
            finishActiveTextEdit(commit: true)
        }
    }

    func control(_: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if textView.hasMarkedText() { return false }
        if commandSelector == #selector(NSResponder.insertNewline(_:)) {
            finishActiveTextEdit(commit: true)
            return true
        }
        if commandSelector == #selector(NSResponder.cancelOperation(_:)) {
            finishActiveTextEdit(commit: false)
            return true
        }
        if commandSelector == #selector(NSResponder.insertTab(_:)) {
            finishActiveTextEdit(commit: true)
            DispatchQueue.main.async { [weak self] in self?.moveFocusHorizontally(delta: 1, beginEdit: true) }
            return true
        }
        if commandSelector == #selector(NSResponder.insertBacktab(_:)) {
            finishActiveTextEdit(commit: true)
            DispatchQueue.main.async { [weak self] in self?.moveFocusHorizontally(delta: -1, beginEdit: true) }
            return true
        }
        return false
    }

    // MARK: - Context Menu

    func buildContextMenu() -> NSMenu {
        let menu = NSMenu()
        menu.delegate = self
        return menu
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let tableView else { return }
        let row = tableView.clickedRow >= 0 ? tableView.clickedRow : (parent.selectedRowIndex ?? -1)
        let col = tableView.clickedColumn >= 1 ? tableView.clickedColumn : max(1, parent.selectedColumnIndex)
        guard row >= 0, row < rows.count else {
            if parent.canEdit {
                addMenuItem(to: menu, title: "新增索引 (⌘⇧N)") { [weak self] in self?.parent.onAddIndex() }
            }
            return
        }
        parent.onSelectCell(row, col)
        populateContextMenu(menu: menu, row: row, tableCol: col, model: rows[row])
    }

    private func populateContextMenu(menu: NSMenu, row: Int, tableCol: Int, model: IndexGridRowModel) {
        addMenuItem(to: menu, title: "复制索引名 (⌘C)") { [weak self] in self?.copyFocusedCellText() }
        guard parent.canEdit else { return }
        menu.addItem(.separator())

        switch model {
        case let .existing(idx):
            let isDropped = parent.draft.dropIndexes.contains(idx.name)
            if idx.kind != .primary, !isDropped {
                addMenuItem(to: menu, title: "重建并编辑此索引 (Drop + Add)") { [weak self] in
                    self?.beginReplacingExistingIndex(idx: idx, targetCol: tableCol)
                }
            }
            let title = isDropped ? "撤销删除标记" : "标记删除索引「\(idx.name)」(⌘⌫)"
            let item = addMenuItem(to: menu, title: title) { [weak self] in
                self?.parent.onMutateDraft { _ = SchemaDraftHelpers.toggleDropIndex(in: &$0, index: idx) }
            }
            item.isEnabled = idx.kind != .primary
        case let .added(addIdx):
            addMenuItem(to: menu, title: "编辑索引列与顺序…") { [weak self] in
                self?.openColumnsPopover(row: row, addIdx: addIdx)
            }
            addMenuItem(to: menu, title: "移除此新增索引 (⌘⌫)") { [weak self] in
                self?.parent.onMutateDraft { $0.addIndexes.removeAll { $0.id == addIdx.id } }
            }
        }
        menu.addItem(.separator())
        addMenuItem(to: menu, title: "新增索引 (⌘⇧N)") { [weak self] in self?.parent.onAddIndex() }
    }

    @discardableResult
    private func addMenuItem(to menu: NSMenu, title: String, action: @escaping () -> Void) -> NSMenuItem {
        let box = MenuActionBox(action: action)
        let item = NSMenuItem(title: title, action: #selector(MenuActionBox.invoke), keyEquivalent: "")
        item.target = box
        item.representedObject = box
        menu.addItem(item)
        return item
    }

    private func reloadRow(_ row: Int) {
        guard let tableView, row >= 0, row < tableView.numberOfRows else { return }
        tableView.reloadData(
            forRowIndexes: IndexSet(integer: row),
            columnIndexes: IndexSet(integersIn: 0 ..< tableView.numberOfColumns)
        )
    }
}
