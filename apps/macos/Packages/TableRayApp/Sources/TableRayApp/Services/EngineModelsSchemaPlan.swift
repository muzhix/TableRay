import Foundation

// MARK: - Single-Table DDL Plan & Apply Outcome Models

public enum AppDdlStepTargetKind: Sendable, Equatable {
    case createTable
    case alterTable
    case addColumn
    case alterColumn
    case dropColumn
    case addIndex
    case dropIndex

    public var isIndexTarget: Bool {
        self == .addIndex || self == .dropIndex
    }
}

public enum AppSchemaRiskLevel: String, Sendable, Equatable {
    case low = "低风险"
    case medium = "中风险"
    case high = "高风险"
}

public enum AppDdlExecutionEligibility: Sendable, Equatable {
    case directLowRisk
    case confirmRequired
    case blockedByPolicy
}

public struct AppDdlPlanStep: Sendable, Equatable, Identifiable {
    public let stepIndex: UInt32
    public let targetKind: AppDdlStepTargetKind
    public let targetName: String
    public let summary: String
    public let sql: String
    public let riskLevel: AppSchemaRiskLevel
    public let requiresConfirmation: Bool
    public let requiresNonTx: Bool
    public let riskReason: String?

    public var id: UInt32 { stepIndex }
}

public struct AppSingleTableDdlPlan: Sendable, Equatable {
    public let planId: String
    public let target: AppObjectIdentity
    public let postApplyTarget: AppObjectIdentity
    public let engineKind: AppEngineKind
    public let baseSnapshotRevision: UInt64
    public let baseSchemaDigest: String
    public let eligibility: AppDdlExecutionEligibility
    public let overallRisk: AppSchemaRiskLevel
    public let transactionNotice: String
    public let steps: [AppDdlPlanStep]
    public let combinedSql: String
    public let uncoveredWarnings: [String]
}

public enum AppDdlApplyOutcome: Sendable, Equatable {
    case succeeded(
        task: AppTaskJobRecord,
        receipt: AppExecutionReceiptRecord,
        refreshedSnapshot: AppTableSchemaSnapshot
    )
    case drifted(latestSnapshot: AppTableSchemaSnapshot, reason: String)
    case failed(
        task: AppTaskJobRecord,
        receipt: AppExecutionReceiptRecord,
        failedStepIndex: UInt32,
        errorSummary: String
    )
    case pendingVerification(
        task: AppTaskJobRecord,
        verificationId: String,
        summary: String
    )
}
