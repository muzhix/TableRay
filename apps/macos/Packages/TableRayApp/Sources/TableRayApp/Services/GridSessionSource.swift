import Foundation

/// Visual/semantic environment tone (orthogonal to `AppSafetyProfile`).
public enum EnvironmentTone: String, Sendable, CaseIterable {
    case dev
    case test
    case staging
    case prod
}

/// Pure semantic & visual environment label attached to a connection profile.
public struct EnvironmentTag: Sendable, Hashable, Identifiable {
    public let id: String
    public let name: String
    public let symbolName: String
    public let tone: EnvironmentTone

    public init(id: String, name: String, symbolName: String, tone: EnvironmentTone) {
        self.id = id
        self.name = name
        self.symbolName = symbolName
        self.tone = tone
    }

    public static let dev = EnvironmentTag(
        id: "env_dev",
        name: "开发",
        symbolName: "circle.fill",
        tone: .dev
    )

    public static let test = EnvironmentTag(
        id: "env_test",
        name: "测试",
        symbolName: "diamond.fill",
        tone: .test
    )

    public static let staging = EnvironmentTag(
        id: "env_staging",
        name: "预发",
        symbolName: "shield.lefthalf.filled",
        tone: .staging
    )

    public static let prod = EnvironmentTag(
        id: "env_prod",
        name: "生产",
        symbolName: "exclamationmark.shield.fill",
        tone: .prod
    )
}

/// Catalog entry shown in `⌘K` Quick Open and bound to a complete `AppObjectIdentity`.
public struct WorkspaceObjectEntry: Sendable, Hashable, Identifiable {
    public let identity: AppObjectIdentity
    public let environmentTag: EnvironmentTag
    public let connectionName: String
    public let dialect: AppEngineKind
    public let safetyProfile: AppSafetyProfile
    public let isDemoData: Bool
    public let isRecent: Bool
    public let defaultQuerySQL: String
    public let primaryKeyColumn: String?

    public var id: String { identity.id }

    /// Fully disambiguated display title carrying environment, database, optional PG schema, and table.
    public var disambiguatedTitle: String {
        if let schema = identity.schema, !schema.isEmpty {
            return "\(environmentTag.name) · \(identity.database) · \(schema) · \(identity.objectName)"
        }
        return "\(environmentTag.name) · \(identity.database) · \(identity.objectName)"
    }

    public init(
        identity: AppObjectIdentity,
        environmentTag: EnvironmentTag,
        connectionName: String,
        dialect: AppEngineKind,
        safetyProfile: AppSafetyProfile,
        isDemoData: Bool,
        isRecent: Bool,
        defaultQuerySQL: String,
        primaryKeyColumn: String?
    ) {
        self.identity = identity
        self.environmentTag = environmentTag
        self.connectionName = connectionName
        self.dialect = dialect
        self.safetyProfile = safetyProfile
        self.isDemoData = isDemoData
        self.isRecent = isRecent
        self.defaultQuerySQL = defaultQuerySQL
        self.primaryKeyColumn = primaryKeyColumn
    }
}

/// Reproducible honest UI states required by `D01` & `DESIGN.md §5.2`.
public enum GridDisplayState: Sendable, Equatable {
    case normal
    case loadingRetainingPrevious
    case empty
    case permissionDenied(detail: String)
    case disconnected(detail: String)
    case truncated(rowsRead: UInt64)
}

/// Unified result snapshot delivered by both synthetic demo and real dual-engine sources.
public struct GridLoadResult: Sendable {
    public let columns: [AppColumnMeta]
    public let rows: [AppTypedRow]
    public let runState: AppRunState
    public let displayState: GridDisplayState
    public let firstBatchLatencyMs: Double
    public let sessionTz: String

    public init(
        columns: [AppColumnMeta],
        rows: [AppTypedRow],
        runState: AppRunState,
        displayState: GridDisplayState,
        firstBatchLatencyMs: Double,
        sessionTz: String
    ) {
        self.columns = columns
        self.rows = rows
        self.runState = runState
        self.displayState = displayState
        self.firstBatchLatencyMs = firstBatchLatencyMs
        self.sessionTz = sessionTz
    }
}

/// Common protocol consumed by `WorkspaceStore` and `DataGrid` so demo and live DBs share one UI.
public protocol GridSessionSource: Sendable {
    var isDemoSource: Bool { get }
    func catalogEntries() async -> [WorkspaceObjectEntry]
    func loadTable(
        entry: WorkspaceObjectEntry,
        simulatedOverride: GridDisplayState?
    ) async throws -> GridLoadResult
    func fetchFullValue(
        entry: WorkspaceObjectEntry,
        row: AppTypedRow,
        column: AppColumnMeta
    ) async throws -> AppTypedValue
    func cancelActiveRun() async
    func closeAllSessions() async
}
