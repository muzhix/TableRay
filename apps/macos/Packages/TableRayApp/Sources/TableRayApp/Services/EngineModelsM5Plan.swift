import Foundation

/// Binding mode distinguishing online profile comparison from offline snapshot comparison.
public enum AppPlanBindingMode: String, Sendable, Equatable {
    case onlineProfiles
    case offlineSnapshots
}

public struct AppRenameDecisionEntry: Sendable, Equatable {
    public let candidateId: String
    public let decision: AppRenameDecision

    public init(candidateId: String, decision: AppRenameDecision) {
        self.candidateId = candidateId
        self.decision = decision
    }
}

/// Request payload for `prepareMigrationPlan`.
public struct AppMigrationPlanRequest: Sendable, Equatable {
    public let bindingMode: AppPlanBindingMode
    public let selectedItemIds: [String]
    public let renameDecisions: [AppRenameDecisionEntry]
    public let filterMetadataOnly: Bool
    public let pgIndexConcurrently: Bool

    public init(
        bindingMode: AppPlanBindingMode,
        selectedItemIds: [String],
        renameDecisions: [AppRenameDecisionEntry],
        filterMetadataOnly: Bool,
        pgIndexConcurrently: Bool
    ) {
        self.bindingMode = bindingMode
        self.selectedItemIds = selectedItemIds
        self.renameDecisions = renameDecisions
        self.filterMetadataOnly = filterMetadataOnly
        self.pgIndexConcurrently = pgIndexConcurrently
    }
}

/// Severity of a read-only precheck query.
public enum AppPrecheckSeverity: String, Sendable, Equatable {
    case info
    case warning
    case critical
}

/// Read-only precheck SQL paired with high-risk migration steps.
public struct AppPrecheckItem: Sendable, Equatable, Identifiable {
    public let id: String
    public let title: String
    public let targetTable: String
    public let severity: AppPrecheckSeverity
    public let sql: String
    public let expectedCondition: String

    public init(
        id: String,
        title: String,
        targetTable: String,
        severity: AppPrecheckSeverity,
        sql: String,
        expectedCondition: String
    ) {
        self.id = id
        self.title = title
        self.targetTable = targetTable
        self.severity = severity
        self.sql = sql
        self.expectedCondition = expectedCondition
    }
}

/// One ordered DDL step inside `AppMigrationPlan`.
public struct AppMigrationStep: Sendable, Equatable, Identifiable {
    public var id: String { "\(stepIndex):\(diffItemId)" }
    public let stepIndex: UInt32
    public let phaseName: String
    public let diffItemId: String
    public let tableKey: String
    public let objectName: String
    public let summary: String
    public let sql: String
    public let riskLevel: AppSchemaRiskLevel
    public let requiresNonTx: Bool
    public let riskReason: String?

    public init(
        stepIndex: UInt32,
        phaseName: String,
        diffItemId: String,
        tableKey: String,
        objectName: String,
        summary: String,
        sql: String,
        riskLevel: AppSchemaRiskLevel,
        requiresNonTx: Bool,
        riskReason: String?
    ) {
        self.stepIndex = stepIndex
        self.phaseName = phaseName
        self.diffItemId = diffItemId
        self.tableKey = tableKey
        self.objectName = objectName
        self.summary = summary
        self.sql = sql
        self.riskLevel = riskLevel
        self.requiresNonTx = requiresNonTx
        self.riskReason = riskReason
    }
}

/// Export format for `exportMigrationBundle`.
public enum AppMigrationBundleMode: String, Sendable, Equatable, CaseIterable {
    case singleSqlFile
    case directoryBundle
}

/// 1.0 PlanOnly migration plan artifact (export-only, never directly executed cross-environment).
public struct AppMigrationPlan: Sendable, Equatable, Identifiable {
    public var id: String { planId }
    public let planId: String
    public let allowedAction: String
    public let dialect: AppDialect
    public let overallRisk: AppSchemaRiskLevel
    public let transactionNotice: String
    public let steps: [AppMigrationStep]
    public let prechecks: [AppPrecheckItem]
    public let unselectedItems: [String]
    public let unresolvedRenames: [String]
    public let uncoveredItems: [AppUncoveredDiffEntry]
    public let permissionGaps: [AppSchemaPermissionGap]
    public let renderedSql: String
    public let renderedSqlDeterministic: String
    public let createdAt: String
    public let persistedToLocalStore: Bool
    public let planJson: String

    /// Convenience read-only precheck SQL document for clipboard copy or precheck-only export.
    public var renderedPrechecksSql: String {
        if prechecks.isEmpty {
            return "-- 当前迁移计划无高风险前置预检查询。\n"
        }
        return prechecks.enumerated().map { idx, item in
            let header = "-- [\(idx + 1)] \(item.title) (\(item.targetTable))\n"
                + "-- 预期条件: \(item.expectedCondition)\n"
            let body = item.sql.hasSuffix(";") ? item.sql : "\(item.sql);"
            return header + body
        }.joined(separator: "\n\n") + "\n"
    }

    public init(
        planId: String,
        allowedAction: String,
        dialect: AppDialect,
        overallRisk: AppSchemaRiskLevel,
        transactionNotice: String,
        steps: [AppMigrationStep],
        prechecks: [AppPrecheckItem],
        unselectedItems: [String],
        unresolvedRenames: [String],
        uncoveredItems: [AppUncoveredDiffEntry],
        permissionGaps: [AppSchemaPermissionGap],
        renderedSql: String,
        renderedSqlDeterministic: String,
        createdAt: String,
        persistedToLocalStore: Bool,
        planJson: String
    ) {
        self.planId = planId
        self.allowedAction = allowedAction
        self.dialect = dialect
        self.overallRisk = overallRisk
        self.transactionNotice = transactionNotice
        self.steps = steps
        self.prechecks = prechecks
        self.unselectedItems = unselectedItems
        self.unresolvedRenames = unresolvedRenames
        self.uncoveredItems = uncoveredItems
        self.permissionGaps = permissionGaps
        self.renderedSql = renderedSql
        self.renderedSqlDeterministic = renderedSqlDeterministic
        self.createdAt = createdAt
        self.persistedToLocalStore = persistedToLocalStore
        self.planJson = planJson
    }
}

/// Receipt returned after atomic migration export.
public struct AppMigrationBundleReceipt: Sendable, Equatable {
    public let planId: String
    public let bundleMode: AppMigrationBundleMode
    public let outputPath: String
    public let writtenFiles: [String]
    public let totalBytes: UInt64

    public init(
        planId: String,
        bundleMode: AppMigrationBundleMode,
        outputPath: String,
        writtenFiles: [String],
        totalBytes: UInt64
    ) {
        self.planId = planId
        self.bundleMode = bundleMode
        self.outputPath = outputPath
        self.writtenFiles = writtenFiles
        self.totalBytes = totalBytes
    }
}
