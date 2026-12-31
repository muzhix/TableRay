import AppKit
import SwiftUI

/// Custom `NSOutlineView` subclass enabling Return-key object opening with IME safety.
@MainActor
final class TableRayObjectOutlineView: NSOutlineView {
    var onReturnPressed: (() -> Void)?

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
    }

    override func keyDown(with event: NSEvent) {
        if event.keyCode == 36 || event.keyCode == 76 {
            onReturnPressed?()
            return
        }
        super.keyDown(with: event)
    }
}

/// AppKit `NSOutlineView` wrapper with unified L1 sidebar surface, dual-track `SF Mono` object identifiers,
/// lazy database/schema expansion, filtering, and context menus.
public struct ObjectBrowserOutlineView: NSViewRepresentable {
    public let rootNodes: [ObjectTreeNode]
    public let filterText: String
    public let onExpandNode: (ObjectTreeNode) -> Void
    public let onOpenObject: (AppObjectSummary) -> Void
    public let onDesignTable: ((AppObjectSummary) -> Void)?
    public let onEditTableProperties: ((AppObjectSummary) -> Void)?
    public let onCreateTable: ((String, String?) -> Void)?
    public let onImportCsv: ((AppObjectSummary) -> Void)?
    public let onNewSqlForContext: (String, String?) -> Void
    public let onRefreshNode: (ObjectTreeNode) -> Void

    public init(
        rootNodes: [ObjectTreeNode],
        filterText: String,
        onExpandNode: @escaping (ObjectTreeNode) -> Void,
        onOpenObject: @escaping (AppObjectSummary) -> Void,
        onDesignTable: ((AppObjectSummary) -> Void)? = nil,
        onEditTableProperties: ((AppObjectSummary) -> Void)? = nil,
        onCreateTable: ((String, String?) -> Void)? = nil,
        onImportCsv: ((AppObjectSummary) -> Void)? = nil,
        onNewSqlForContext: @escaping (String, String?) -> Void,
        onRefreshNode: @escaping (ObjectTreeNode) -> Void
    ) {
        self.rootNodes = rootNodes
        self.filterText = filterText
        self.onExpandNode = onExpandNode
        self.onOpenObject = onOpenObject
        self.onDesignTable = onDesignTable
        self.onEditTableProperties = onEditTableProperties
        self.onCreateTable = onCreateTable
        self.onImportCsv = onImportCsv
        self.onNewSqlForContext = onNewSqlForContext
        self.onRefreshNode = onRefreshNode
    }

    public func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    public func makeNSView(context: Context) -> NSScrollView {
        let scrollView = NSScrollView()
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.borderType = .noBorder
        scrollView.drawsBackground = false

        let outline = TableRayObjectOutlineView()
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("ObjectName"))
        column.resizingMask = .autoresizingMask
        outline.addTableColumn(column)
        outline.outlineTableColumn = column
        outline.headerView = nil
        outline.style = .inset
        outline.backgroundColor = .clear
        outline.rowSizeStyle = .custom
        outline.rowHeight = 23
        outline.indentationPerLevel = 12
        outline.floatsGroupRows = false
        outline.dataSource = context.coordinator
        outline.delegate = context.coordinator
        outline.target = context.coordinator
        outline.doubleAction = #selector(Coordinator.handleDoubleClick(_:))
        outline.menu = context.coordinator.buildContextMenu()
        outline.onReturnPressed = { [weak coordinator = context.coordinator] in
            coordinator?.openSelectedObject()
        }

        scrollView.documentView = outline
        context.coordinator.outlineView = outline
        return scrollView
    }

    public func updateNSView(_ nsView: NSScrollView, context: Context) {
        context.coordinator.parent = self
        guard let outline = nsView.documentView as? NSOutlineView else { return }
        outline.reloadData()
        context.coordinator.applyAutoExpansions(in: outline, nodes: rootNodes)
    }
}

public extension ObjectBrowserOutlineView {
    @MainActor
    final class Coordinator: NSObject, NSOutlineViewDataSource, NSOutlineViewDelegate, NSMenuDelegate {
        var parent: ObjectBrowserOutlineView
        weak var outlineView: NSOutlineView?
        private var autoExpandedNodes: Set<ObjectIdentifier> = []

        init(parent: ObjectBrowserOutlineView) {
            self.parent = parent
        }

        func applyAutoExpansions(in outline: NSOutlineView, nodes: [ObjectTreeNode]) {
            let isFiltering = !parent.filterText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            for node in nodes {
                let nodeKey = ObjectIdentifier(node)
                if isFiltering || (node.shouldAutoExpand && !autoExpandedNodes.contains(nodeKey)) {
                    outline.expandItem(node)
                    if !isFiltering {
                        autoExpandedNodes.insert(nodeKey)
                    }
                }
                if let children = node.children {
                    applyAutoExpansions(in: outline, nodes: children)
                }
            }
        }

        private func filteredChildren(of item: Any?) -> [ObjectTreeNode] {
            let list: [ObjectTreeNode] = if let node = item as? ObjectTreeNode {
                node.children ?? []
            } else {
                parent.rootNodes
            }
            let query = parent.filterText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            guard !query.isEmpty else { return list }
            return list.filter { nodeMatches($0, query: query) }
        }

        private func nodeMatches(_ node: ObjectTreeNode, query: String) -> Bool {
            if node.displayTitle.lowercased().contains(query) {
                return true
            }
            return (node.children ?? []).contains { nodeMatches($0, query: query) }
        }

        public func outlineView(_: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int {
            filteredChildren(of: item).count
        }

        public func outlineView(_: NSOutlineView, child index: Int, ofItem item: Any?) -> Any {
            filteredChildren(of: item)[index]
        }

        public func outlineView(_: NSOutlineView, isItemExpandable item: Any) -> Bool {
            (item as? ObjectTreeNode)?.isExpandable ?? false
        }

        public func outlineView(_: NSOutlineView, shouldSelectItem item: Any) -> Bool {
            guard let node = item as? ObjectTreeNode else { return false }
            return !node.isSectionHeader
        }

        public func outlineViewItemWillExpand(_ notification: Notification) {
            guard let node = notification.userInfo?["NSObject"] as? ObjectTreeNode else { return }
            if !node.isLoaded {
                parent.onExpandNode(node)
            }
        }

        public func outlineView(_ outlineView: NSOutlineView, viewFor _: NSTableColumn?, item: Any) -> NSView? {
            guard let node = item as? ObjectTreeNode else { return nil }
            if node.isSectionHeader {
                return makeSectionCell(in: outlineView, title: node.displayTitle)
            }
            let cellId = NSUserInterfaceItemIdentifier("ObjectTreeItemCell")
            let cell = (outlineView.makeView(withIdentifier: cellId, owner: nil) as? NSTableCellView)
                ?? makeItemCell(identifier: cellId)
            cell.textField?.stringValue = node.displayTitle
            cell.textField?.font = SemanticTokens.sidebarIdentifierNSFont
            if let sym = node.symbolName {
                let config = NSImage.SymbolConfiguration(pointSize: 12, weight: .regular)
                cell.imageView?.image = NSImage(
                    systemSymbolName: sym,
                    accessibilityDescription: node.displayTitle
                )?.withSymbolConfiguration(config)
                cell.imageView?.contentTintColor = node.symbolTintColor
            } else {
                cell.imageView?.image = nil
            }
            if case let .object(summary) = node.kind, !summary.isAccessible {
                cell.textField?.textColor = .tertiaryLabelColor
            } else if case .placeholder = node.kind {
                cell.textField?.textColor = .tertiaryLabelColor
            } else {
                cell.textField?.textColor = .labelColor
            }
            return cell
        }

        @objc func handleDoubleClick(_ sender: NSOutlineView) {
            let row = sender.clickedRow
            guard row >= 0, let node = sender.item(atRow: row) as? ObjectTreeNode else { return }
            if case let .object(summary) = node.kind {
                parent.onOpenObject(summary)
            }
        }

        func openSelectedObject() {
            guard let outlineView, outlineView.selectedRow >= 0,
                  let node = outlineView.item(atRow: outlineView.selectedRow) as? ObjectTreeNode,
                  case let .object(summary) = node.kind
            else { return }
            parent.onOpenObject(summary)
        }

        func buildContextMenu() -> NSMenu {
            let menu = NSMenu()
            menu.delegate = self
            return menu
        }

        public func menuNeedsUpdate(_ menu: NSMenu) {
            menu.removeAllItems()
            guard let node = clickedNode() else { return }
            switch node.kind {
            case let .object(summary):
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
                }
                menu.addItem(.separator())
                menu.addItem(makeMenuItem("在此上下文新建 SQL 标签 (⌘T)", action: #selector(contextNewSql)))
                menu.addItem(makeMenuItem("复制完整对象名", action: #selector(contextCopyQualifiedName)))
                menu.addItem(.separator())
                menu.addItem(makeMenuItem("刷新", action: #selector(contextRefresh)))
            case .database, .schema:
                if parent.onCreateTable != nil {
                    menu.addItem(makeMenuItem("新建表…", action: #selector(contextCreateTable)))
                }
                menu.addItem(makeMenuItem("在此上下文新建 SQL 标签 (⌘T)", action: #selector(contextNewSql)))
                menu.addItem(.separator())
                menu.addItem(makeMenuItem("刷新", action: #selector(contextRefresh)))
            case .section, .placeholder:
                menu.addItem(makeMenuItem("刷新", action: #selector(contextRefresh)))
            }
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
            case let .object(obj):
                parent.onCreateTable?(obj.identity.database, obj.identity.schema)
            case .section, .placeholder:
                break
            }
        }

        @objc private func contextImportCsv() {
            if case let .object(summary) = clickedNode()?.kind {
                parent.onImportCsv?(summary)
            }
        }

        @objc private func contextNewSql() {
            guard let node = clickedNode() else { return }
            switch node.kind {
            case let .database(dbEntry): parent.onNewSqlForContext(dbEntry.name, nil)
            case let .schema(database, schema): parent.onNewSqlForContext(database, schema.name)
            case let .object(obj): parent.onNewSqlForContext(obj.identity.database, obj.identity.schema)
            case .section, .placeholder: break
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
}

private extension ObjectBrowserOutlineView.Coordinator {
    func makeSectionCell(in outlineView: NSOutlineView, title: String) -> NSTableCellView {
        let cellId = NSUserInterfaceItemIdentifier("ObjectTreeSectionCell")
        let cell = (outlineView.makeView(withIdentifier: cellId, owner: nil) as? NSTableCellView)
            ?? {
                let view = NSTableCellView()
                view.identifier = cellId
                let field = NSTextField(labelWithString: "")
                field.translatesAutoresizingMaskIntoConstraints = false
                field.lineBreakMode = .byTruncatingTail
                field.font = SemanticTokens.sidebarSectionNSFont
                field.textColor = .secondaryLabelColor
                view.addSubview(field)
                view.textField = field
                NSLayoutConstraint.activate([
                    field.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 2),
                    field.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -4),
                    field.centerYAnchor.constraint(equalTo: view.centerYAnchor),
                ])
                return view
            }()
        cell.textField?.stringValue = title
        return cell
    }

    func makeItemCell(identifier: NSUserInterfaceItemIdentifier) -> NSTableCellView {
        let cell = NSTableCellView()
        cell.identifier = identifier
        let icon = NSImageView()
        icon.translatesAutoresizingMaskIntoConstraints = false
        let field = NSTextField(labelWithString: "")
        field.translatesAutoresizingMaskIntoConstraints = false
        field.lineBreakMode = .byTruncatingTail
        cell.addSubview(icon)
        cell.addSubview(field)
        cell.imageView = icon
        cell.textField = field
        NSLayoutConstraint.activate([
            icon.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 2),
            icon.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
            icon.widthAnchor.constraint(equalToConstant: 14),
            icon.heightAnchor.constraint(equalToConstant: 14),
            field.leadingAnchor.constraint(equalTo: icon.trailingAnchor, constant: 6),
            field.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -4),
            field.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
        ])
        return cell
    }
}
