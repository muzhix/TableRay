import AppKit

/// Dynamic context menu (`NSMenuDelegate`) and clipboard/edit menu actions
/// for `GridTableViewRepresentable.Coordinator`.
extension GridTableViewRepresentable.Coordinator: NSMenuDelegate {
    func buildContextMenu() -> NSMenu {
        let menu = NSMenu()
        menu.delegate = self
        return menu
    }

    public func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let (gridRow, ordinal) = targetRowAndOrdinal(),
              let kind = rowKind(for: gridRow)
        else { return }

        let canEdit = parent.onEditCell != nil
        switch kind {
        case .existing:
            populateExistingRowMenu(menu, canEdit: canEdit)
        case .inserted:
            populateInsertedRowMenu(menu, ordinal: ordinal, canEdit: canEdit)
        }
    }

    private func populateExistingRowMenu(_ menu: NSMenu, canEdit: Bool) {
        menu.addItem(makeMenuItem("精确复制单元格原值 (⌘C)", action: #selector(contextCopyCell)))
        menu.addItem(makeMenuItem("复制整行为 JSON", action: #selector(contextCopyRowJson)))
        menu.addItem(.separator())
        if canEdit {
            menu.addItem(makeMenuItem("原位编辑单元格 (↵)", action: #selector(contextInlineEditCell)))
            menu.addItem(makeMenuItem("在弹窗中编辑 (⇧↵)", action: #selector(contextEditCellSheet)))
            menu.addItem(makeMenuItem("设为 NULL", action: #selector(contextSetNull)))
            menu.addItem(makeMenuItem("设为空字符串 \"\"", action: #selector(contextSetEmpty)))
            menu.addItem(makeMenuItem("撤销此单元格修改", action: #selector(contextRevertCell)))
            menu.addItem(.separator())
            menu.addItem(makeMenuItem("复制当前行为新行", action: #selector(contextDuplicateRow)))
            menu.addItem(makeMenuItem("新增一行 (⌘⇧N)", action: #selector(contextAppendInsertRow)))
            menu.addItem(makeMenuItem("标记 / 取消删除当前行 (⌘⌫)", action: #selector(contextToggleDeleteRow)))
            menu.addItem(.separator())
        }
        menu.addItem(makeMenuItem("在右侧检查器查看整行 (Space)", action: #selector(contextInspectRow)))
        menu.addItem(makeMenuItem("以此值筛选当前列", action: #selector(contextFilterByCell)))
    }

    private func populateInsertedRowMenu(_ menu: NSMenu, ordinal: Int, canEdit: Bool) {
        let colInfo = columnEditInfo(forOrdinal: ordinal)
        if canEdit {
            menu.addItem(makeMenuItem("原位编辑单元格 (↵)", action: #selector(contextInlineEditCell)))
            menu.addItem(makeMenuItem("在弹窗中编辑 (⇧↵)", action: #selector(contextEditCellSheet)))
            menu.addItem(makeMenuItem("设为 DEFAULT（库默认值）", action: #selector(contextSetDefault)))
            if colInfo?.meta.nullable == true {
                menu.addItem(makeMenuItem("设为 NULL", action: #selector(contextSetNull)))
            }
            if colInfo?.editMode.allowsInlineTextEdit == true || colInfo?.isPrimaryKey == true {
                menu.addItem(makeMenuItem("设为空字符串 \"\"", action: #selector(contextSetEmpty)))
            }
            menu.addItem(makeMenuItem("恢复默认占位", action: #selector(contextRevertCell)))
            menu.addItem(.separator())
            menu.addItem(makeMenuItem("复制为新行", action: #selector(contextDuplicateRow)))
            menu.addItem(makeMenuItem("新增一行 (⌘⇧N)", action: #selector(contextAppendInsertRow)))
            menu.addItem(makeMenuItem("移除此待新增行 (⌘⌫)", action: #selector(contextRemoveInsertedRow)))
            menu.addItem(.separator())
        }
        menu.addItem(makeMenuItem("精确复制单元格原值 (⌘C)", action: #selector(contextCopyCell)))
        menu.addItem(makeMenuItem("在右侧检查器查看整行 (Space)", action: #selector(contextInspectRow)))
    }

    func makeMenuItem(_ title: String, action: Selector) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
        item.target = self
        return item
    }

    @objc func contextCopyCell() {
        guard let (row, ordinal) = targetRowAndOrdinal(), let kind = rowKind(for: row) else { return }
        copyCell(gridRow: row, kind: kind, ordinal: ordinal)
    }

    @objc func contextCopyRowJson() {
        guard let (row, _) = targetRowAndOrdinal(), case let .existing(rowIdx) = rowKind(for: row) else { return }
        if let onCopyRowAsJson = parent.onCopyRowAsJson {
            onCopyRowAsJson(rowIdx)
        } else {
            let json = GridColumnLayoutHelper.rowAsPrettyJson(
                columns: parent.columns,
                row: parent.rows[rowIdx]
            )
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(json, forType: .string)
        }
    }

    @objc func contextInspectRow() {
        guard let (row, ordinal) = targetRowAndOrdinal() else { return }
        parent.onSelectCell(row, ordinal)
        parent.onSpacePressed()
    }

    @objc func contextFilterByCell() {
        guard let (row, ordinal) = targetRowAndOrdinal(),
              case let .existing(rowIdx) = rowKind(for: row),
              let colMeta = parent.columns.first(where: { Int($0.ordinal) == ordinal }),
              ordinal < parent.rows[rowIdx].values.count
        else { return }
        parent.onFilterByCellValue?(colMeta.name, parent.rows[rowIdx].values[ordinal])
    }

    @objc func contextInlineEditCell() {
        guard let (row, ordinal) = targetRowAndOrdinal() else { return }
        startEditingCell(gridRow: row, columnOrdinal: ordinal, forceSheet: false, initialTypedText: nil)
    }

    @objc func contextEditCellSheet() {
        if let (row, ordinal) = targetRowAndOrdinal() { parent.onEditCell?(row, ordinal) }
    }

    @objc func contextSetNull() {
        if let (row, ordinal) = targetRowAndOrdinal() { parent.onSetNullCell?(row, ordinal) }
    }

    @objc func contextSetEmpty() {
        if let (row, ordinal) = targetRowAndOrdinal() { parent.onSetEmptyCell?(row, ordinal) }
    }

    @objc func contextSetDefault() {
        if let (row, ordinal) = targetRowAndOrdinal() { parent.onSetDefaultCell?(row, ordinal) }
    }

    @objc func contextRevertCell() {
        if let (row, ordinal) = targetRowAndOrdinal() { parent.onRevertCell?(row, ordinal) }
    }

    @objc func contextToggleDeleteRow() {
        guard let (row, _) = targetRowAndOrdinal(), case let .existing(idx) = rowKind(for: row) else { return }
        parent.onToggleDeleteRow?(idx)
    }

    @objc func contextRemoveInsertedRow() {
        guard let (row, _) = targetRowAndOrdinal(), case let .inserted(idx) = rowKind(for: row) else { return }
        parent.onRemoveInsertedRow?(idx)
    }

    @objc func contextDuplicateRow() {
        if let (row, _) = targetRowAndOrdinal() { parent.onDuplicateRow?(row) }
    }

    @objc func contextAppendInsertRow() { parent.onAppendInsertRow?() }
}
