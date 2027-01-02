import Foundation

/// Models for sidebar persistent saved queries, recent local `.sql` files, and paginated query history
/// (`docs/sidebar-queries-history-design.md §6`).
public struct AppQueryHistoryPage: Sendable, Equatable {
    public let entries: [AppQueryHistoryEntry]
    public let totalCount: UInt64
    public let hasMore: Bool
}

public enum AppQueryHistoryStatusFilter: String, Sendable, CaseIterable, Identifiable {
    case all = "全部状态"
    case success = "仅成功"
    case failed = "仅失败或取消"
    case unknown = "断线待核实"

    public var id: String { rawValue }

    public var engineKey: String? {
        switch self {
        case .all: nil
        case .success: "success"
        case .failed: "failed"
        case .unknown: "unknown"
        }
    }
}

public struct AppSavedQueryEntry: Sendable, Equatable, Identifiable {
    public let savedQueryId: String
    public let connectionId: String?
    public let engineKind: AppEngineKind?
    public let title: String
    public let databaseName: String?
    public let schemaName: String?
    public let sqlText: String
    public let folderName: String
    public let isPinned: Bool
    public let createdAt: String
    public let updatedAt: String
    public let lastOpenedAt: String?

    public var id: String { savedQueryId }
    public var isGlobalDialectScope: Bool { connectionId == nil }
}

public struct AppSavedQueryDraft: Sendable, Equatable {
    public var savedQueryId: String?
    public var connectionId: String?
    public var engineKind: AppEngineKind?
    public var title: String
    public var databaseName: String?
    public var schemaName: String?
    public var sqlText: String
    public var folderName: String
    public var isPinned: Bool

    public init(
        savedQueryId: String? = nil,
        connectionId: String? = nil,
        engineKind: AppEngineKind? = nil,
        title: String,
        databaseName: String? = nil,
        schemaName: String? = nil,
        sqlText: String,
        folderName: String = "",
        isPinned: Bool = false
    ) {
        self.savedQueryId = savedQueryId
        self.connectionId = connectionId
        self.engineKind = engineKind
        self.title = title
        self.databaseName = databaseName
        self.schemaName = schemaName
        self.sqlText = sqlText
        self.folderName = folderName
        self.isPinned = isPinned
    }
}

public struct AppRecentSqlFileEntry: Sendable, Equatable, Identifiable {
    public let recentFileId: String
    public let connectionId: String
    public let filePath: String
    public let displayName: String
    public let lastOpenedAt: String

    public var id: String { recentFileId }
}
