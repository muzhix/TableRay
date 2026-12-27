import AppKit
import SwiftUI

/// Node model for the lazy-loading AppKit `NSOutlineView` object browser (MySQL 2-level / PG 3-level).
public final class ObjectTreeNode: NSObject {
    public enum Kind {
        case section(title: String, autoExpand: Bool)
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

    public var shouldAutoExpand: Bool {
        switch kind {
        case let .section(_, autoExpand): autoExpand
        case let .schema(_, entry): entry.isDefault && isLoaded
        case .database, .object, .placeholder: false
        }
    }

    public var isSectionHeader: Bool {
        if case .section = kind { return true }
        return false
    }

    public var displayTitle: String {
        switch kind {
        case let .section(title, _): title
        case let .database(dbEntry): dbEntry.name
        case let .schema(_, schema): schema.isDefault ? "\(schema.name)（默认）" : schema.name
        case let .object(obj): obj.identity.objectName
        case let .placeholder(msg): msg
        }
    }

    public var symbolName: String? {
        switch kind {
        case .section: nil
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

    @MainActor public var symbolTintColor: NSColor {
        switch kind {
        case .section, .placeholder:
            .tertiaryLabelColor
        case let .database(dbEntry):
            dbEntry.accessible ? .secondaryLabelColor : .tertiaryLabelColor
        case .schema:
            .systemPurple
        case let .object(obj):
            if !obj.isAccessible {
                .tertiaryLabelColor
            } else if obj.identity.objectType == .view {
                .systemTeal
            } else {
                .systemBlue
            }
        }
    }
}

/// Custom `NSOutlineView` subclass enabling Return-key object opening with IME safety.
@MainActor
final class TableRayObjectOutlineView: NSOutlineView {
    var onReturnPressed: (() -> Void)?

    override func keyDown(with event: NSEvent) {
        if event.keyCode == 36 || event.keyCode == 76 {
            onReturnPressed?()
            return
        }
        super.keyDown(with: event)
    }
}

/// AppKit `NSOutlineView` wrapper with native `sourceList` aesthetics, dual-track `SF Mono` object identifiers,
/// lazy database/schema expansion, filtering, and context menus.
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
        scrollView.drawsBackground = false

        let outline = TableRayObjectOutlineView()
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("ObjectName"))
        column.resizingMask = .autoresizingMask
        outline.addTableColumn(column)
        outline.outlineTableColumn = column
        outline.headerView = nil
        outline.style = .sourceList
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
    final class Coordinator: NSObject, NSOutlineViewDataSource, NSOutlineViewDelegate {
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

        private func makeSectionCell(in outlineView: NSOutlineView, title: String) -> NSTableCellView {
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

        private func makeItemCell(identifier: NSUserInterfaceItemIdentifier) -> NSTableCellView {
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
}
