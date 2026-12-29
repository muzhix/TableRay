import AppKit

/// Context menu, clipboard copy, and text extraction helpers for `StructureGridCoordinator`.
extension StructureGridCoordinator {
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
                addMenuItem(to: menu, title: "新增列 (⌘⇧N)") { [weak self] in self?.parent.onAddColumn() }
            }
            addMenuItem(to: menu, title: "编辑表属性…") { [weak self] in self?.parent.onEditTableProperties() }
            return
        }
        parent.onSelectCell(row, col)
        populateContextMenu(menu: menu, row: row, tableCol: col, model: rows[row])
    }

    private func populateContextMenu(menu: NSMenu, row: Int, tableCol: Int, model: StructureGridRowModel) {
        if parent.canEdit {
            addMenuItem(to: menu, title: "编辑此单元格") { [weak self] in
                self?.beginEditForCell(row: row, tableCol: tableCol, initialTypedText: nil)
            }
        }
        addMenuItem(to: menu, title: "复制单元格值 (⌘C)") { [weak self] in self?.copyFocusedCellText() }
        menu.addItem(.separator())

        switch model {
        case let .existing(col):
            appendExistingRowMenuItems(menu: menu, col: col)
        case let .added(addCol):
            if parent.canEdit {
                addMenuItem(to: menu, title: "移除此新增列 (⌘⌫)") { [weak self] in
                    self?.parent.onMutateDraft { SchemaDraftHelpers.removeAddedColumn(in: &$0, id: addCol.id) }
                }
            }
        }
        if parent.canEdit {
            menu.addItem(.separator())
            addMenuItem(to: menu, title: "新增列 (⌘⇧N)") { [weak self] in self?.parent.onAddColumn() }
        }
        menu.addItem(.separator())
        addMenuItem(to: menu, title: "编辑表属性…") { [weak self] in self?.parent.onEditTableProperties() }
    }

    private func appendExistingRowMenuItems(menu: NSMenu, col: AppColumnSchemaSpec) {
        guard parent.canEdit else { return }
        let isAltered = parent.draft.alterColumns.contains { $0.originalName == col.name }
        let isDropped = parent.draft.dropColumns.contains(col.name)
        if isAltered || isDropped {
            addMenuItem(to: menu, title: "撤销此列修改") { [weak self] in
                self?.parent.onMutateDraft { draft in
                    draft.alterColumns.removeAll { $0.originalName == col.name }
                    draft.dropColumns.removeAll { $0 == col.name }
                }
            }
        }
        let deleteTitle = isDropped ? "撤销删除标记" : "标记删除列「\(col.name)」(⌘⌫)"
        let item = addMenuItem(to: menu, title: deleteTitle) { [weak self] in
            self?.parent.onMutateDraft { _ = SchemaDraftHelpers.toggleDropColumn(in: &$0, column: col) }
        }
        item.isEnabled = !col.isPrimaryKey
    }

    func copyFocusedCellText() {
        guard let row = parent.selectedRowIndex, row >= 0, row < rows.count else { return }
        let colId = columnId(for: parent.selectedColumnIndex) ?? .name
        let text = plainTextForCopy(row: rows[row], column: colId)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    @discardableResult
    func addMenuItem(to menu: NSMenu, title: String, action: @escaping () -> Void) -> NSMenuItem {
        let box = MenuActionBox(action: action)
        let item = NSMenuItem(title: title, action: #selector(MenuActionBox.invoke), keyEquivalent: "")
        item.target = box
        item.representedObject = box
        menu.addItem(item)
        return item
    }

    func currentEditableText(row: StructureGridRowModel, column: StructureGridColumnId) -> String {
        switch row {
        case let .existing(col):
            editableTextForExisting(col: col, column: column)
        case let .added(addCol):
            editableTextForAdded(addCol: addCol, column: column)
        }
    }

    private func editableTextForExisting(col: AppColumnSchemaSpec, column: StructureGridColumnId) -> String {
        let alter = parent.draft.alterColumns.first { $0.originalName == col.name }
        switch column {
        case .name: return alter?.newName ?? col.name
        case .dataType: return alter?.dataType ?? col.dataType
        case .defaultValue:
            return SchemaDraftHelpers.editableDefaultText(for: alter?.defaultValue ?? col.defaultValue)
        case .comment: return alter?.comment ?? col.comment ?? ""
        default: return ""
        }
    }

    private func editableTextForAdded(addCol: AppDraftAddColumn, column: StructureGridColumnId) -> String {
        switch column {
        case .name: addCol.name
        case .dataType: addCol.dataType
        case .defaultValue: SchemaDraftHelpers.editableDefaultText(for: addCol.defaultValue)
        case .comment: addCol.comment ?? ""
        default: ""
        }
    }

    private func plainTextForCopy(row: StructureGridRowModel, column: StructureGridColumnId) -> String {
        switch row {
        case let .existing(col):
            copyTextForExisting(col: col, column: column)
        case let .added(addCol):
            copyTextForAdded(addCol: addCol, column: column)
        }
    }

    private func copyTextForExisting(col: AppColumnSchemaSpec, column: StructureGridColumnId) -> String {
        let alter = parent.draft.alterColumns.first { $0.originalName == col.name }
        switch column {
        case .rowNumber: return "\(col.ordinal + 1)"
        case .name: return alter?.newName ?? col.name
        case .dataType: return alter?.dataType ?? col.dataType
        case .notNull: return (alter?.nullable ?? col.nullable) ? "NULL" : "NOT NULL"
        case .defaultValue: return (alter?.defaultValue ?? col.defaultValue).displayLabel
        case .extra: return col.extraDisplay
        case .comment: return alter?.comment ?? col.comment ?? ""
        }
    }

    private func copyTextForAdded(addCol: AppDraftAddColumn, column: StructureGridColumnId) -> String {
        switch column {
        case .name: addCol.name
        case .dataType: addCol.dataType
        case .notNull: addCol.nullable ? "NULL" : "NOT NULL"
        case .defaultValue: addCol.defaultValue.displayLabel
        case .comment: addCol.comment ?? ""
        default: ""
        }
    }

    func placeholderText(for column: StructureGridColumnId) -> String {
        switch column {
        case .name: "列名"
        case .defaultValue: "空=无默认, NULL, 字面量或表达式"
        case .comment: "列注释"
        default: ""
        }
    }

    func reloadRow(_ row: Int) {
        guard let tableView, row >= 0, row < tableView.numberOfRows else { return }
        tableView.reloadData(
            forRowIndexes: IndexSet(integer: row),
            columnIndexes: IndexSet(integersIn: 0 ..< tableView.numberOfColumns)
        )
    }
}

/// Shared closure-bridging target for AppKit `NSMenuItem`s in schema & index grids.
@MainActor
final class MenuActionBox: NSObject {
    let action: () -> Void
    init(action: @escaping () -> Void) { self.action = action }
    @objc func invoke() { action() }
}
