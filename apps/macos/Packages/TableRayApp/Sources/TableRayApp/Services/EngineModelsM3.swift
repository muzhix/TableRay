import Foundation

public enum AppColumnEditMode: Sendable, Equatable {
    case editable
    case nullOnlyWhenNullable(reason: String)
    case readOnly(reason: String)

    public var allowsInlineTextEdit: Bool {
        if case .editable = self { return true }
        return false
    }

    public var allowsSettingNull: Bool {
        switch self {
        case .editable, .nullOnlyWhenNullable: true
        case .readOnly: false
        }
    }
}

public struct AppColumnEditInfo: Sendable, Equatable, Identifiable {
    public let meta: AppColumnMeta
    public let isPrimaryKey: Bool
    public let isGenerated: Bool
    public let isAutoIncrementOrIdentity: Bool
    public let hasDefault: Bool
    public let editMode: AppColumnEditMode

    public var id: UInt32 { meta.ordinal }

    public init(
        meta: AppColumnMeta,
        isPrimaryKey: Bool,
        isGenerated: Bool,
        isAutoIncrementOrIdentity: Bool,
        hasDefault: Bool,
        editMode: AppColumnEditMode
    ) {
        self.meta = meta; self.isPrimaryKey = isPrimaryKey; self.isGenerated = isGenerated
        self.isAutoIncrementOrIdentity = isAutoIncrementOrIdentity
        self.hasDefault = hasDefault; self.editMode = editMode
    }
}

public struct AppTableEditCapability: Sendable, Equatable {
    public let target: AppObjectIdentity
    public let schemaDigest: String
    public let editable: Bool
    public let readOnlyReason: String?
    public let primaryKeyColumns: [String]
    public let columns: [AppColumnEditInfo]

    public init(
        target: AppObjectIdentity,
        schemaDigest: String,
        editable: Bool,
        readOnlyReason: String?,
        primaryKeyColumns: [String],
        columns: [AppColumnEditInfo]
    ) {
        self.target = target; self.schemaDigest = schemaDigest; self.editable = editable
        self.readOnlyReason = readOnlyReason; self.primaryKeyColumns = primaryKeyColumns
        self.columns = columns
    }
}

public struct AppRowInsertDraft: Sendable, Equatable {
    public let clientRowKey: String
    public let cells: [AppNamedTypedValue]

    public init(clientRowKey: String, cells: [AppNamedTypedValue]) {
        self.clientRowKey = clientRowKey
        self.cells = cells
    }
}

public struct AppRowUpdateDraft: Sendable, Equatable {
    public let rowIdentity: AppRowIdentity
    public let loadedOriginalCells: [AppNamedTypedValue]
    public let changedCells: [AppNamedTypedValue]

    public init(
        rowIdentity: AppRowIdentity,
        loadedOriginalCells: [AppNamedTypedValue],
        changedCells: [AppNamedTypedValue]
    ) {
        self.rowIdentity = rowIdentity
        self.loadedOriginalCells = loadedOriginalCells
        self.changedCells = changedCells
    }
}

public struct AppRowDeleteDraft: Sendable, Equatable {
    public let rowIdentity: AppRowIdentity
    public let loadedOriginalCells: [AppNamedTypedValue]

    public init(rowIdentity: AppRowIdentity, loadedOriginalCells: [AppNamedTypedValue]) {
        self.rowIdentity = rowIdentity
        self.loadedOriginalCells = loadedOriginalCells
    }
}

public struct AppEditDraftSubmission: Sendable, Equatable {
    public let target: AppObjectIdentity
    public let baseSchemaDigest: String
    public let inserts: [AppRowInsertDraft]
    public let updates: [AppRowUpdateDraft]
    public let deletes: [AppRowDeleteDraft]

    public init(
        target: AppObjectIdentity,
        baseSchemaDigest: String,
        inserts: [AppRowInsertDraft],
        updates: [AppRowUpdateDraft],
        deletes: [AppRowDeleteDraft]
    ) {
        self.target = target
        self.baseSchemaDigest = baseSchemaDigest
        self.inserts = inserts
        self.updates = updates
        self.deletes = deletes
    }
}

public enum AppRowPlanStep: Sendable, Equatable {
    case insert(AppRowInsertDraft)
    case update(AppRowUpdateDraft)
    case delete(AppRowDeleteDraft)
}

public struct AppRowChangePlan: Sendable, Equatable, Identifiable {
    public let planId: String
    public let target: AppObjectIdentity
    public let baseSchemaDigest: String
    public let steps: [AppRowPlanStep]
    public let insertCount: UInt32
    public let updateCount: UInt32
    public let deleteCount: UInt32
    public let changedCellCount: UInt32
    public let previewSql: [String]
    public let readablePreviewSql: [String]
    public let requiresProtectedConfirmation: Bool
    public let protectedTargetLabel: String
    public let unacknowledgedDbVerifications: [String]
    public let createdAt: String

    public var id: String { planId }

    public init(
        planId: String,
        target: AppObjectIdentity,
        baseSchemaDigest: String,
        steps: [AppRowPlanStep],
        insertCount: UInt32,
        updateCount: UInt32,
        deleteCount: UInt32,
        changedCellCount: UInt32,
        previewSql: [String],
        readablePreviewSql: [String] = [],
        requiresProtectedConfirmation: Bool,
        protectedTargetLabel: String,
        unacknowledgedDbVerifications: [String],
        createdAt: String
    ) {
        self.planId = planId
        self.target = target
        self.baseSchemaDigest = baseSchemaDigest
        self.steps = steps
        self.insertCount = insertCount
        self.updateCount = updateCount
        self.deleteCount = deleteCount
        self.changedCellCount = changedCellCount
        self.previewSql = previewSql
        self.readablePreviewSql = readablePreviewSql
        self.requiresProtectedConfirmation = requiresProtectedConfirmation
        self.protectedTargetLabel = protectedTargetLabel
        self.unacknowledgedDbVerifications = unacknowledgedDbVerifications
        self.createdAt = createdAt
    }
}

public struct AppWriteApproval: Sendable, Equatable {
    public let expectedConfigRevision: UInt64
    public let protectedConfirmationText: String?
    public let acknowledgedDbVerifications: [String]
    public let riskConfirmed: Bool

    public init(
        expectedConfigRevision: UInt64,
        protectedConfirmationText: String? = nil,
        acknowledgedDbVerifications: [String] = [],
        riskConfirmed: Bool = false
    ) {
        self.expectedConfigRevision = expectedConfigRevision
        self.protectedConfirmationText = protectedConfirmationText
        self.acknowledgedDbVerifications = acknowledgedDbVerifications
        self.riskConfirmed = riskConfirmed
    }
}

public enum AppConflictKind: Sendable, Equatable {
    case valueChanged
    case rowAlreadyDeleted
}

public struct AppConflictRecord: Sendable, Equatable, Identifiable {
    public let id: String
    public let rowIdentity: AppRowIdentity
    public let columnName: String
    public let kind: AppConflictKind
    public let originalValue: AppTypedValue
    public let currentValue: AppTypedValue
    public let intendedValue: AppTypedValue?

    public var pkSummary: String {
        rowIdentity.pkValues
            .map { "\($0.columnName)=\(TypedValueFormatter.exactRawString(for: $0.value))" }
            .joined(separator: ", ")
    }
}

public enum AppRowApplyOutcome: Sendable, Equatable {
    case committed(taskId: String, receiptId: String, inserted: UInt64, updated: UInt64, deleted: UInt64)
    case committedReadbackFailed(
        taskId: String,
        receiptId: String,
        inserted: UInt64,
        updated: UInt64,
        deleted: UInt64,
        readbackErrorDetail: String
    )
    case conflict(taskId: String, receiptId: String, conflicts: [AppConflictRecord])
    case pendingVerification(
        taskId: String,
        receiptId: String,
        verificationId: String,
        errorDetail: String
    )
}

public enum AppTaskKind: String, Sendable, Equatable {
    case rowApply
    case ddlApply
    case export
    case importData
    case scriptRun

    public var displayTitle: String {
        switch self {
        case .rowApply: "行变更提交"
        case .ddlApply: "结构变更"
        case .export: "流式导出"
        case .importData: "数据导入"
        case .scriptRun: "脚本执行"
        }
    }
}

public enum AppTaskStatus: String, Sendable, Equatable {
    case running
    case succeeded
    case failed
    case cancelled
    case pendingVerification

    public var displayTitle: String {
        switch self {
        case .running: "运行中"
        case .succeeded: "已完成"
        case .failed: "失败"
        case .cancelled: "已取消"
        case .pendingVerification: "待核实"
        }
    }
}

public struct AppTaskProgress: Sendable, Equatable {
    public let rowsProcessed: UInt64
    public let totalRowsEstimate: UInt64?
    public let bytesWritten: UInt64
    public let elapsedMs: UInt64
    public let phaseLabel: String
    public let outputPath: String?

    public init(
        rowsProcessed: UInt64,
        totalRowsEstimate: UInt64?,
        bytesWritten: UInt64,
        elapsedMs: UInt64,
        phaseLabel: String,
        outputPath: String? = nil
    ) {
        self.rowsProcessed = rowsProcessed
        self.totalRowsEstimate = totalRowsEstimate
        self.bytesWritten = bytesWritten
        self.elapsedMs = elapsedMs
        self.phaseLabel = phaseLabel
        self.outputPath = outputPath
    }
}

public struct AppTaskJobRecord: Sendable, Equatable, Identifiable {
    public let taskId: String
    public let taskKind: AppTaskKind
    public let connectionId: String
    public let planId: String?
    public let scopeSummary: String
    public let status: AppTaskStatus
    public let progress: AppTaskProgress
    public let startedAt: String
    public let finishedAt: String?

    public var id: String { taskId }
}

public struct AppExecutionReceiptRecord: Sendable, Equatable, Identifiable {
    public let receiptId: String
    public let taskId: String
    public let stepIndex: UInt32
    public let phase: String
    public let affectedSummary: String
    public let errorCategory: String?
    public let serverCode: UInt32?
    public let sqlstate: String?
    public let safeToRetry: Bool
    public let verificationGuide: String?
    public let recordedAt: String

    public var id: String { receiptId }
}

public struct AppAttentionSummary: Sendable, Equatable {
    public let openVerificationCount: UInt32
    public let failedAttentionCount: UInt32
    public let runningTaskCount: UInt32

    public static let idle = AppAttentionSummary(
        openVerificationCount: 0,
        failedAttentionCount: 0,
        runningTaskCount: 0
    )

    public var menuBarState: MenuBarStatusState {
        if openVerificationCount > 0 || failedAttentionCount > 0 {
            return .attention
        }
        if runningTaskCount > 0 {
            return .busy
        }
        return .idle
    }
}

public enum AppVerificationExpectedRowOp: Sendable, Equatable {
    case insert
    case update
    case delete
}

public enum AppVerificationRowProbeStatus: Sendable, Equatable {
    case matchedIntended
    case matchedOriginal
    case diverged
    case needsManualCheck
}

public struct AppVerificationRowProbeDetail: Sendable, Equatable, Identifiable {
    public let id: String
    public let rowOp: AppVerificationExpectedRowOp
    public let rowIdentity: AppRowIdentity?
    public let status: AppVerificationRowProbeStatus
    public let expectedCells: [AppNamedTypedValue]
    public let actualCells: [AppNamedTypedValue]
    public let note: String
}

public enum AppVerificationProbeVerdict: Sendable, Equatable {
    case allMatchedCommitted
    case stillAtOriginal
    case mixedOrNeedsManualCheck
}

public struct AppVerificationProbeResult: Sendable, Equatable {
    public let verificationId: String
    public let verdict: AppVerificationProbeVerdict
    public let summary: String
    public let rowDetails: [AppVerificationRowProbeDetail]
}
