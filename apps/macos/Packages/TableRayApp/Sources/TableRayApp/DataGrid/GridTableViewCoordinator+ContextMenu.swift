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
        menu.addItem(makeCopyAsSubmenuItem())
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

    private func makeCopyAsSubmenuItem() -> NSMenuItem {
        let rows = targetExistingRowIndices()
        let title = rows.count > 1 ? "复制为（已选 \(rows.count) 行）" : "复制为"
        let rootItem = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        let sub = NSMenu(title: title)
        sub.autoenablesItems = false
        sub.addItem(makeMenuItem("SQL INSERT 语句（批量）", action: #selector(contextCopySqlInsertExtended)))
        sub.addItem(makeMenuItem("SQL INSERT 语句（逐行）", action: #selector(contextCopySqlInsertSingle)))

        let updateTitle = parent.canCopyAsSqlUpdate ? "SQL UPDATE 语句" : "SQL UPDATE 语句（需完整主键）"
        let updateItem = makeMenuItem(updateTitle, action: #selector(contextCopySqlUpdate))
        updateItem.isEnabled = parent.canCopyAsSqlUpdate
        sub.addItem(updateItem)

        sub.addItem(.separator())
        sub.addItem(makeMenuItem("TSV（列名与数据）", action: #selector(contextCopyTsvHeaderAndData)))
        sub.addItem(makeMenuItem("TSV（仅数据）", action: #selector(contextCopyTsvDataOnly)))
        sub.addItem(makeMenuItem("TSV（仅列名）", action: #selector(contextCopyTsvHeaderOnly)))
        sub.addItem(makeMenuItem("CSV（含列名）", action: #selector(contextCopyCsv)))

        sub.addItem(.separator())
        sub.addItem(makeMenuItem("JSON（格式化）", action: #selector(contextCopyRowJson)))
        sub.addItem(makeMenuItem("Markdown 表格", action: #selector(contextCopyMarkdown)))
        rootItem.submenu = sub
        return rootItem
    }

    private func targetExistingRowIndices() -> [Int] {
        guard let (clickedRow, _) = targetRowAndOrdinal() else { return [] }
        if let tableView, tableView.selectedRowIndexes.contains(clickedRow), tableView.selectedRowIndexes.count > 1 {
            return tableView.selectedRowIndexes
                .compactMap { row -> Int? in
                    if case let .existing(idx) = rowKind(for: row) { return idx }
                    return nil
                }
                .sorted()
        }
        if case let .existing(idx) = rowKind(for: clickedRow) {
            return [idx]
        }
        return []
    }

    private func dispatchCopyRowsAs(_ format: AppCopyAsFormat) {
        let indices = targetExistingRowIndices()
        guard !indices.isEmpty else { return }
        if let onCopyRowsAs = parent.onCopyRowsAs {
            onCopyRowsAs(indices, format)
            return
        }
        if case .json = format, let first = indices.first {
            let json = GridColumnLayoutHelper.rowAsPrettyJson(
                columns: parent.columns,
                row: parent.rows[first]
            )
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(json, forType: .string)
        }
    }

    @objc func contextCopyRowJson() {
        let indices = targetExistingRowIndices()
        guard !indices.isEmpty else { return }
        if let onCopyRowsAs = parent.onCopyRowsAs {
            onCopyRowsAs(indices, .json(pretty: true, preserveBigNumbersAsString: true))
            return
        }
        guard let rowIdx = indices.first else { return }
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

    @objc func contextCopySqlInsertExtended() {
        dispatchCopyRowsAs(.sqlInsert(includeColumnNames: true, extended: true))
    }

    @objc func contextCopySqlInsertSingle() {
        dispatchCopyRowsAs(.sqlInsert(includeColumnNames: true, extended: false))
    }

    @objc func contextCopySqlUpdate() {
        guard parent.canCopyAsSqlUpdate else { return }
        dispatchCopyRowsAs(.sqlUpdate)
    }

    @objc func contextCopyTsvHeaderAndData() {
        dispatchCopyRowsAs(.tsv(includeHeader: true, headerOnly: false))
    }

    @objc func contextCopyTsvDataOnly() {
        dispatchCopyRowsAs(.tsv(includeHeader: false, headerOnly: false))
    }

    @objc func contextCopyTsvHeaderOnly() {
        dispatchCopyRowsAs(.tsv(includeHeader: true, headerOnly: true))
    }

    @objc func contextCopyCsv() {
        dispatchCopyRowsAs(.csv(includeHeader: true, mode: .rfc4180Lossless))
    }

    @objc func contextCopyMarkdown() {
        dispatchCopyRowsAs(.markdownTable)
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
