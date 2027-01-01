import AppKit

/// Node model for the lazy-loading AppKit `NSOutlineView` object browser (MySQL 2-level / PG 3-level).
public final class ObjectTreeNode: NSObject {
    public enum Kind {
        case section(title: String, autoExpand: Bool, containerDatabase: String? = nil)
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
        case let .section(_, autoExpand, _): autoExpand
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
        case let .section(title, _, _): title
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
