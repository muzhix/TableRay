import Foundation

/// Scope of a database schema snapshot captured for cross-environment comparison.
public enum AppSnapshotScopeKind: Sendable, Equatable, Hashable {
    case wholeDatabase
    case singleSchema(schemaName: String)
    case singleTable(schemaName: String?, tableName: String)

    public var isSingleTable: Bool {
        if case .singleTable = self { return true }
        return false
    }

    public var singleTableName: String? {
        if case let .singleTable(_, name) = self { return name }
        return nil
    }
}

/// Stable identity of one comparison endpoint.
public struct AppCompareEndpointIdentity: Sendable, Equatable, Hashable {
    public let connectionId: String
    public let configRevision: UInt64
    public let accountContext: String
    public let engineKind: AppEngineKind
    public let serverVersion: String
    public let database: String
    public let schema: String?

    public init(
        connectionId: String,
        configRevision: UInt64,
        accountContext: String,
        engineKind: AppEngineKind,
        serverVersion: String,
        database: String,
        schema: String?
    ) {
        self.connectionId = connectionId
        self.configRevision = configRevision
        self.accountContext = accountContext
        self.engineKind = engineKind
        self.serverVersion = serverVersion
        self.database = database
        self.schema = schema
    }

    public var scopeDisplayName: String {
        if let schema, !schema.isEmpty {
            return "\(database).\(schema)"
        }
        return database
    }
}

/// Human-readable display & safety metadata attached to one comparison endpoint.
public struct AppCompareEndpointDisplay: Sendable, Equatable {
    public let connectionName: String
    public let environmentTag: EnvironmentTag
    public let safetyProfile: AppSafetyProfile

    public init(
        connectionName: String,
        environmentTag: EnvironmentTag,
        safetyProfile: AppSafetyProfile
    ) {
        self.connectionName = connectionName
        self.environmentTag = environmentTag
        self.safetyProfile = safetyProfile
    }
}

/// Permission gap recorded when capturing a database schema snapshot.
public struct AppSchemaPermissionGap: Sendable, Equatable, Identifiable {
    public var id: String { "\(scopeLabel):\(objectName ?? ""):\(reason)" }
    public let scopeLabel: String
    public let objectName: String?
    public let reason: String

    public init(scopeLabel: String, objectName: String?, reason: String) {
        self.scopeLabel = scopeLabel
        self.objectName = objectName
        self.reason = reason
    }
}

/// High-level summary of a captured or loaded `DatabaseSchemaSnapshot`.
/// The canonical JSON payload (`snapshotJson`) is passed verbatim back to Rust for diff/plan.
public struct AppDatabaseSchemaSnapshot: Sendable, Equatable, Identifiable {
    public var id: String { snapshotId }
    public let snapshotId: String
    public let endpoint: AppCompareEndpointIdentity
    public let display: AppCompareEndpointDisplay
    public let scope: AppSnapshotScopeKind
    public let snapshotRevision: UInt64
    public let schemaDigest: String
    public let capturedAt: String
    public let tableCount: UInt32
    public let tableNames: [String]
    public let uncoveredCount: UInt32
    public let permissionGaps: [AppSchemaPermissionGap]
    public let snapshotJson: String

    public init(
        snapshotId: String,
        endpoint: AppCompareEndpointIdentity,
        display: AppCompareEndpointDisplay,
        scope: AppSnapshotScopeKind,
        snapshotRevision: UInt64,
        schemaDigest: String,
        capturedAt: String,
        tableCount: UInt32,
        tableNames: [String],
        uncoveredCount: UInt32,
        permissionGaps: [AppSchemaPermissionGap],
        snapshotJson: String
    ) {
        self.snapshotId = snapshotId
        self.endpoint = endpoint
        self.display = display
        self.scope = scope
        self.snapshotRevision = snapshotRevision
        self.schemaDigest = schemaDigest
        self.capturedAt = capturedAt
        self.tableCount = tableCount
        self.tableNames = tableNames
        self.uncoveredCount = uncoveredCount
        self.permissionGaps = permissionGaps
        self.snapshotJson = snapshotJson
    }
}

/// Which side of the comparison an uncovered object belongs to.
public enum AppCompareSide: String, Sendable, Equatable {
    case desired
    case target
    case both
}

/// Diff change category.
public enum AppDiffCategory: String, Sendable, Equatable, CaseIterable {
    case addition
    case modification
    case deletion
}

/// Whether a diff item changes table structure or only metadata (comments / charset / collation / engine).
public enum AppDiffSignificance: String, Sendable, Equatable {
    case structural
    case metadataOnly
}

/// Object kind inside a table diff.
public enum AppDiffObjectKind: String, Sendable, Equatable {
    case table
    case column
    case index
    case tableMeta
}

/// One deterministic diff item produced by `diffSchemaSnapshots`.
public struct AppSchemaDiffItem: Sendable, Equatable, Identifiable {
    public var id: String { diffItemId }
    public let diffItemId: String
    public let tableKey: String
    public let schemaName: String?
    public let tableName: String
    public let objectName: String
    public let objectKind: AppDiffObjectKind
    public let category: AppDiffCategory
    public let significance: AppDiffSignificance
    public let riskLevel: AppSchemaRiskLevel
    public let defaultSelected: Bool
    public let summary: String
    public let desiredSummary: String?
    public let targetSummary: String?
    public let riskReason: String?
    public let affectedByRenameCandidateId: String?

    public var isMetadataOnly: Bool {
        significance == .metadataOnly
    }

    public init(
        diffItemId: String,
        tableKey: String,
        schemaName: String?,
        tableName: String,
        objectName: String,
        objectKind: AppDiffObjectKind,
        category: AppDiffCategory,
        significance: AppDiffSignificance,
        riskLevel: AppSchemaRiskLevel,
        defaultSelected: Bool,
        summary: String,
        desiredSummary: String?,
        targetSummary: String?,
        riskReason: String?,
        affectedByRenameCandidateId: String?
    ) {
        self.diffItemId = diffItemId
        self.tableKey = tableKey
        self.schemaName = schemaName
        self.tableName = tableName
        self.objectName = objectName
        self.objectKind = objectKind
        self.category = category
        self.significance = significance
        self.riskLevel = riskLevel
        self.defaultSelected = defaultSelected
        self.summary = summary
        self.desiredSummary = desiredSummary
        self.targetSummary = targetSummary
        self.riskReason = riskReason
        self.affectedByRenameCandidateId = affectedByRenameCandidateId
    }
}

/// Explicit 3-way adjudication state for a rename candidate.
public enum AppRenameDecision: String, Sendable, Equatable, CaseIterable {
    case unresolved
    case renameColumn
    case separateDropAndAdd
}

/// Heuristic rename candidate requiring explicit human adjudication (never auto-selected).
public struct AppRenameCandidate: Sendable, Equatable, Identifiable {
    public var id: String { candidateId }
    public let candidateId: String
    public let tableKey: String
    public let schemaName: String?
    public let tableName: String
    public let oldColumnName: String
    public let newColumnName: String
    public let oldColumnSummary: String
    public let newColumnSummary: String
    public let compatibilityScore: UInt32
    public let alsoAltersDefinition: Bool
    public let riskLevel: AppSchemaRiskLevel
    public let affectedIndexNames: [String]
    public let renameDiffItemId: String
    public let separateAddDiffItemId: String
    public let separateDropDiffItemId: String

    public init(
        candidateId: String,
        tableKey: String,
        schemaName: String?,
        tableName: String,
        oldColumnName: String,
        newColumnName: String,
        oldColumnSummary: String,
        newColumnSummary: String,
        compatibilityScore: UInt32,
        alsoAltersDefinition: Bool,
        riskLevel: AppSchemaRiskLevel,
        affectedIndexNames: [String],
        renameDiffItemId: String,
        separateAddDiffItemId: String,
        separateDropDiffItemId: String
    ) {
        self.candidateId = candidateId
        self.tableKey = tableKey
        self.schemaName = schemaName
        self.tableName = tableName
        self.oldColumnName = oldColumnName
        self.newColumnName = newColumnName
        self.oldColumnSummary = oldColumnSummary
        self.newColumnSummary = newColumnSummary
        self.compatibilityScore = compatibilityScore
        self.alsoAltersDefinition = alsoAltersDefinition
        self.riskLevel = riskLevel
        self.affectedIndexNames = affectedIndexNames
        self.renameDiffItemId = renameDiffItemId
        self.separateAddDiffItemId = separateAddDiffItemId
        self.separateDropDiffItemId = separateDropDiffItemId
    }
}

/// Object outside 1.0 auto-DDL coverage (always surfaced in diff & exported SQL comments).
public struct AppUncoveredDiffEntry: Sendable, Equatable, Identifiable {
    public var id: String { "\(sourceSide.rawValue):\(category):\(tableKey ?? ""):\(name)" }
    public let sourceSide: AppCompareSide
    public let tableKey: String?
    public let category: String
    public let name: String
    public let reason: String

    public init(
        sourceSide: AppCompareSide,
        tableKey: String?,
        category: String,
        name: String,
        reason: String
    ) {
        self.sourceSide = sourceSide
        self.tableKey = tableKey
        self.category = category
        self.name = name
        self.reason = reason
    }
}

/// Complete schema comparison result between desired (source) and target snapshots.
public struct AppSchemaDiff: Sendable, Equatable {
    public let desiredEndpoint: AppCompareEndpointIdentity
    public let targetEndpoint: AppCompareEndpointIdentity
    public let desiredDisplay: AppCompareEndpointDisplay
    public let targetDisplay: AppCompareEndpointDisplay
    public let desiredSnapshotId: String
    public let targetSnapshotId: String
    public let desiredSnapshotRevision: UInt64
    public let targetSnapshotRevision: UInt64
    public let desiredSchemaDigest: String
    public let targetSchemaDigest: String
    public let scope: AppSnapshotScopeKind
    public let additions: [AppSchemaDiffItem]
    public let modifications: [AppSchemaDiffItem]
    public let deletions: [AppSchemaDiffItem]
    public let renameCandidates: [AppRenameCandidate]
    public let unsupportedOrUncovered: [AppUncoveredDiffEntry]
    public let permissionGaps: [AppSchemaPermissionGap]

    public var allItems: [AppSchemaDiffItem] {
        additions + modifications + deletions
    }

    public init(
        desiredEndpoint: AppCompareEndpointIdentity,
        targetEndpoint: AppCompareEndpointIdentity,
        desiredDisplay: AppCompareEndpointDisplay,
        targetDisplay: AppCompareEndpointDisplay,
        desiredSnapshotId: String,
        targetSnapshotId: String,
        desiredSnapshotRevision: UInt64,
        targetSnapshotRevision: UInt64,
        desiredSchemaDigest: String,
        targetSchemaDigest: String,
        scope: AppSnapshotScopeKind,
        additions: [AppSchemaDiffItem],
        modifications: [AppSchemaDiffItem],
        deletions: [AppSchemaDiffItem],
        renameCandidates: [AppRenameCandidate],
        unsupportedOrUncovered: [AppUncoveredDiffEntry],
        permissionGaps: [AppSchemaPermissionGap]
    ) {
        self.desiredEndpoint = desiredEndpoint
        self.targetEndpoint = targetEndpoint
        self.desiredDisplay = desiredDisplay
        self.targetDisplay = targetDisplay
        self.desiredSnapshotId = desiredSnapshotId
        self.targetSnapshotId = targetSnapshotId
        self.desiredSnapshotRevision = desiredSnapshotRevision
        self.targetSnapshotRevision = targetSnapshotRevision
        self.desiredSchemaDigest = desiredSchemaDigest
        self.targetSchemaDigest = targetSchemaDigest
        self.scope = scope
        self.additions = additions
        self.modifications = modifications
        self.deletions = deletions
        self.renameCandidates = renameCandidates
        self.unsupportedOrUncovered = unsupportedOrUncovered
        self.permissionGaps = permissionGaps
    }
}
