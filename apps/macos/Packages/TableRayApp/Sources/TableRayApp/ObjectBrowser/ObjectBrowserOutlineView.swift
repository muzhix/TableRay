import AppKit
import SwiftUI

/// Node model for the lazy-loading AppKit `NSOutlineView` object browser (MySQL 2-level / PG 3-level).
public final class ObjectTreeNode: NSObject {
    public enum Kind {
        case section(title: String)
        case database(AppDatabaseEntry)
        case schema(database: String, entry: AppSchemaNamespaceEntry)
        case object(AppObjectSummary)
        case placeholder(String)
    }

    public let id: String
    public let kind: Kind
    public var children: [ObjectTreeNode]?
    public var isLoaded: Bool

    public init(id: String, kind: Kind, children: [ObjectTreeNode]? = nil, isLoaded: Bool = false) {
        self.id = id
        self.kind = kind
        self.children = children
        self.isLoaded = isLoaded
    }

    public var isExpandable: Bool {
        switch kind {
        case .section, .database, .schema: true
        case .object, .placeholder: false
        }
    }

    public var displayTitle: String {
        switch kind {
        case let .section(title): title
        case let .database(dbEntry): dbEntry.name
        case let .schema(_, schema): schema.isDefault ? "\(schema.name)（默认）" : schema.name
        case let .object(obj): obj.identity.objectName
        case let .placeholder(msg): msg
        }
    }

    public var symbolName: String {
        switch kind {
        case .section: "folder"
        case let .database(dbEntry): dbEntry.accessible ? "cylinder.split.1x2" : "lock.fill"
        case .schema: "square.stack.3d.up"
        case let .object(obj):
            if !obj.isAccessible {
                "lock.fill"
            } else if obj.identity.objectType == .view {
                "eye"
            } else {
                "tablecells"
            }
        case .placeholder: "ellipsis"
        }
    }
}

/// AppKit `NSOutlineView` wrapper supporting lazy database/schema expansion, filtering, and context menus.
public struct ObjectBrowserOutlineView: NSViewRepresentable {
    public let rootNodes: [ObjectTreeNode]
    public let filterText: String
    public let onExpandNode: (ObjectTreeNode) -> Void
    public let onOpenObject: (AppObjectSummary) -> Void
    public let onNewSqlForContext: (String, String?) -> Void
    public let onRefreshNode: (ObjectTreeNode) -> Void

    public init(
        rootNodes: [ObjectTreeNode],
        filterText: String,
        onExpandNode: @escaping (ObjectTreeNode) -> Void,
        onOpenObject: @escaping (AppObjectSummary) -> Void,
        onNewSqlForContext: @escaping (String, String?) -> Void,
        onRefreshNode: @escaping (ObjectTreeNode) -> Void
    ) {
        self.rootNodes = rootNodes
        self.filterText = filterText
        self.onExpandNode = onExpandNode
        self.onOpenObject = onOpenObject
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

        let outline = NSOutlineView()
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("ObjectName"))
        column.resizingMask = .autoresizingMask
        outline.addTableColumn(column)
        outline.outlineTableColumn = column
        outline.headerView = nil
        outline.rowSizeStyle = .small
        outline.indentationPerLevel = 14
        outline.dataSource = context.coordinator
        outline.delegate = context.coordinator
        outline.target = context.coordinator
        outline.doubleAction = #selector(Coordinator.handleDoubleClick(_:))
        outline.menu = context.coordinator.buildContextMenu()

        scrollView.documentView = outline
        context.coordinator.outlineView = outline
        return scrollView
    }

    public func updateNSView(_ nsView: NSScrollView, context: Context) {
        context.coordinator.parent = self
        guard let outline = nsView.documentView as? NSOutlineView else { return }
        outline.reloadData()
        for root in rootNodes {
            if case .section = root.kind {
                outline.expandItem(root)
            }
        }
    }

    @MainActor
    public final class Coordinator: NSObject, NSOutlineViewDataSource, NSOutlineViewDelegate {
        var parent: ObjectBrowserOutlineView
        weak var outlineView: NSOutlineView?

        init(parent: ObjectBrowserOutlineView) {
            self.parent = parent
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

        public func outlineViewItemWillExpand(_ notification: Notification) {
            guard let node = notification.userInfo?["NSObject"] as? ObjectTreeNode else { return }
            if !node.isLoaded {
                parent.onExpandNode(node)
            }
        }

        public func outlineView(_ outlineView: NSOutlineView, viewFor _: NSTableColumn?, item: Any) -> NSView? {
            guard let node = item as? ObjectTreeNode else { return nil }
            let cellId = NSUserInterfaceItemIdentifier("ObjectTreeCell")
            let cell = (outlineView.makeView(withIdentifier: cellId, owner: nil) as? NSTableCellView)
                ?? makeCellView(identifier: cellId)
            cell.textField?.stringValue = node.displayTitle
            cell.imageView?.image = NSImage(
                systemSymbolName: node.symbolName,
                accessibilityDescription: node.displayTitle
            )
            if case let .object(summary) = node.kind, !summary.isAccessible {
                cell.textField?.textColor = .secondaryLabelColor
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

        func buildContextMenu() -> NSMenu {
            let menu = NSMenu()
            menu.addItem(makeMenuItem("打开对象", action: #selector(contextOpenObject)))
            menu.addItem(makeMenuItem("在此上下文新建 SQL 标签 (⌘T)", action: #selector(contextNewSql)))
            menu.addItem(makeMenuItem("复制完整对象名", action: #selector(contextCopyQualifiedName)))
            menu.addItem(.separator())
            menu.addItem(makeMenuItem("刷新", action: #selector(contextRefresh)))
            return menu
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

        @objc private func contextRefresh() {
            if let node = clickedNode() {
                parent.onRefreshNode(node)
            }
        }

        private func makeCellView(identifier: NSUserInterfaceItemIdentifier) -> NSTableCellView {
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
                icon.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 4),
                icon.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
                icon.widthAnchor.constraint(equalToConstant: 15),
                icon.heightAnchor.constraint(equalToConstant: 15),
                field.leadingAnchor.constraint(equalTo: icon.trailingAnchor, constant: 6),
                field.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -4),
                field.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
            ])
            return cell
        }
    }
}
