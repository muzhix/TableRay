import AppKit

/// Context menu population and action dispatch for `ObjectBrowserOutlineView.Coordinator`.
public extension ObjectBrowserOutlineView.Coordinator {
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let node = clickedNode() else { return }
        switch node.kind {
        case let .object(summary):
            populateObjectMenu(menu, summary: summary)
        case .database, .schema:
            populateContainerMenu(menu)
        case let .section(_, _, containerDatabase) where containerDatabase != nil:
            populateContainerMenu(menu)
        case .section, .placeholder:
            menu.addItem(makeMenuItem("刷新", action: #selector(contextRefresh)))
        }
    }

    private func populateObjectMenu(_ menu: NSMenu, summary: AppObjectSummary) {
        menu.addItem(makeMenuItem(
            summary.identity.objectType == .table ? "打开表数据" : "打开对象",
            action: #selector(contextOpenObject)
        ))
        if summary.identity.objectType == .table, summary.isAccessible {
            if parent.onDesignTable != nil {
                menu.addItem(makeMenuItem("设计表结构", action: #selector(contextDesignTable)))
            }
            if parent.onEditTableProperties != nil {
                menu.addItem(makeMenuItem("编辑表属性…", action: #selector(contextEditTableProperties)))
            }
            if parent.onImportCsv != nil {
                menu.addItem(makeMenuItem("导入 CSV…", action: #selector(contextImportCsv)))
            }
            if parent.onExportTable != nil {
                menu.addItem(makeMenuItem("导出表数据 / SQL…", action: #selector(contextExportTable)))
            }
            if parent.onQuickDumpTableSql != nil {
                menu.addItem(makeDumpSqlSubmenu(
                    structureAction: #selector(contextDumpTableStructureOnly),
                    structureAndDataAction: #selector(contextDumpTableStructureAndData)
                ))
            }
            if parent.onCompareWithOtherEnv != nil {
                menu.addItem(makeMenuItem("与其他环境比较…", action: #selector(contextCompareWithOtherEnv)))
            }
        }
        menu.addItem(.separator())
        menu.addItem(makeMenuItem("在此上下文新建 SQL 标签 (⌘T)", action: #selector(contextNewSql)))
        menu.addItem(makeMenuItem("复制完整对象名", action: #selector(contextCopyQualifiedName)))
        menu.addItem(.separator())
        menu.addItem(makeMenuItem("刷新", action: #selector(contextRefresh)))
    }

    private func populateContainerMenu(_ menu: NSMenu) {
        if parent.onCreateTable != nil {
            menu.addItem(makeMenuItem("新建表…", action: #selector(contextCreateTable)))
        }
        if parent.onExportContainerMultiTable != nil {
            menu.addItem(makeMenuItem("批量导出多表 SQL…", action: #selector(contextExportContainerMultiTable)))
        }
        if parent.onQuickDumpContainerSql != nil {
            menu.addItem(makeDumpSqlSubmenu(
                structureAction: #selector(contextDumpContainerStructureOnly),
                structureAndDataAction: #selector(contextDumpContainerStructureAndData)
            ))
        }
        if parent.onCompareWithOtherEnv != nil {
            menu.addItem(makeMenuItem("与其他环境比较…", action: #selector(contextCompareWithOtherEnv)))
        }
        menu.addItem(makeMenuItem("在此上下文新建 SQL 标签 (⌘T)", action: #selector(contextNewSql)))
        menu.addItem(.separator())
        menu.addItem(makeMenuItem("刷新", action: #selector(contextRefresh)))
    }

    private func makeMenuItem(_ title: String, action: Selector) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
        item.target = self
        return item
    }

    private func clickedNode() -> ObjectTreeNode? {
        guard let outlineView else { return nil }
        let row = outlineView.clickedRow >= 0 ? outlineView.clickedRow : outlineView.selectedRow
        guard row >= 0 else { return nil }
        return outlineView.item(atRow: row) as? ObjectTreeNode
    }

    @objc private func contextOpenObject() {
        if case let .object(summary) = clickedNode()?.kind {
            parent.onOpenObject(summary)
        }
    }

    @objc private func contextDesignTable() {
        if case let .object(summary) = clickedNode()?.kind {
            parent.onDesignTable?(summary)
        }
    }

    @objc private func contextEditTableProperties() {
        if case let .object(summary) = clickedNode()?.kind {
            parent.onEditTableProperties?(summary)
        }
    }

    @objc private func contextCreateTable() {
        guard let node = clickedNode() else { return }
        switch node.kind {
        case let .database(dbEntry):
            parent.onCreateTable?(dbEntry.name, nil)
        case let .schema(database, schema):
            parent.onCreateTable?(database, schema.name)
        case let .section(_, _, containerDatabase):
            if let database = containerDatabase {
                parent.onCreateTable?(database, nil)
            }
        case let .object(obj):
            parent.onCreateTable?(obj.identity.database, obj.identity.schema)
        case .placeholder:
            break
        }
    }

    @objc private func contextImportCsv() {
        if case let .object(summary) = clickedNode()?.kind {
            parent.onImportCsv?(summary)
        }
    }

    private func makeDumpSqlSubmenu(
        structureAction: Selector,
        structureAndDataAction: Selector
    ) -> NSMenuItem {
        let root = NSMenuItem(title: "转储 SQL 文件", action: nil, keyEquivalent: "")
        let sub = NSMenu(title: "转储 SQL 文件")
        sub.addItem(makeMenuItem("结构与数据 (.sql)…", action: structureAndDataAction))
        sub.addItem(makeMenuItem("仅结构 (.sql)…", action: structureAction))
        root.submenu = sub
        return root
    }

    @objc private func contextExportTable() {
        if case let .object(summary) = clickedNode()?.kind {
            parent.onExportTable?(summary)
        }
    }

    @objc private func contextDumpTableStructureOnly() {
        if case let .object(summary) = clickedNode()?.kind {
            parent.onQuickDumpTableSql?(summary, .structureOnly)
        }
    }

    @objc private func contextDumpTableStructureAndData() {
        if case let .object(summary) = clickedNode()?.kind {
            parent.onQuickDumpTableSql?(summary, .structureAndData)
        }
    }

    @objc private func contextExportContainerMultiTable() {
        guard let (database, schema) = clickedContainerContext() else { return }
        parent.onExportContainerMultiTable?(database, schema)
    }

    @objc private func contextDumpContainerStructureOnly() {
        guard let (database, schema) = clickedContainerContext() else { return }
        parent.onQuickDumpContainerSql?(database, schema, .structureOnly)
    }

    @objc private func contextDumpContainerStructureAndData() {
        guard let (database, schema) = clickedContainerContext() else { return }
        parent.onQuickDumpContainerSql?(database, schema, .structureAndData)
    }

    private func clickedContainerContext() -> (String, String?)? {
        guard let node = clickedNode() else { return nil }
        switch node.kind {
        case let .database(dbEntry):
            return (dbEntry.name, nil)
        case let .schema(database, schema):
            return (database, schema.name)
        case let .section(_, _, containerDatabase):
            return containerDatabase.map { ($0, nil) }
        case let .object(obj):
            return (obj.identity.database, obj.identity.schema)
        case .placeholder:
            return nil
        }
    }

    @objc private func contextCompareWithOtherEnv() {
        guard let node = clickedNode() else { return }
        switch node.kind {
        case let .database(dbEntry):
            parent.onCompareWithOtherEnv?(dbEntry.name, nil, nil)
        case let .schema(database, schema):
            parent.onCompareWithOtherEnv?(database, schema.name, nil)
        case let .section(_, _, containerDatabase):
            if let database = containerDatabase {
                parent.onCompareWithOtherEnv?(database, nil, nil)
            }
        case let .object(obj):
            parent.onCompareWithOtherEnv?(obj.identity.database, obj.identity.schema, obj.identity.objectName)
        case .placeholder:
            break
        }
    }

    @objc private func contextNewSql() {
        guard let node = clickedNode() else { return }
        switch node.kind {
        case let .database(dbEntry): parent.onNewSqlForContext(dbEntry.name, nil)
        case let .schema(database, schema): parent.onNewSqlForContext(database, schema.name)
        case let .section(_, _, containerDatabase):
            if let database = containerDatabase {
                parent.onNewSqlForContext(database, nil)
            }
        case let .object(obj): parent.onNewSqlForContext(obj.identity.database, obj.identity.schema)
        case .placeholder: break
        }
    }

    @objc private func contextCopyQualifiedName() {
        guard case let .object(obj) = clickedNode()?.kind else { return }
        let qualified = if let schema = obj.identity.schema, !schema.isEmpty {
            "\(obj.identity.database).\(schema).\(obj.identity.objectName)"
        } else {
            "\(obj.identity.database).\(obj.identity.objectName)"
        }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(qualified, forType: .string)
    }

    @objc func contextRefresh() {
        if let node = clickedNode() {
            parent.onRefreshNode(node)
        }
    }
}
