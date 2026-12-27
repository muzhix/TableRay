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
    public let requiresProtectedConfirmation: Bool
    public let protectedTargetLabel: String
    public let unacknowledgedDbVerifications: [String]
    public let createdAt: String

    public var id: String { planId }
}

public struct AppWriteApproval: Sendable, Equatable {
    public let expectedConfigRevision: UInt64
    public let protectedConfirmationText: String?
    public let acknowledgedDbVerifications: [String]

    public init(
        expectedConfigRevision: UInt64,
        protectedConfirmationText: String? = nil,
        acknowledgedDbVerifications: [String] = []
    ) {
        self.expectedConfigRevision = expectedConfigRevision
        self.protectedConfirmationText = protectedConfirmationText
        self.acknowledgedDbVerifications = acknowledgedDbVerifications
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

public enum AppCsvExportMode: String, Sendable, Equatable, CaseIterable {
    case rfc4180Lossless
    case spreadsheetSafe
}

public enum AppCsvNullSentinel: Sendable, Equatable {
    case emptyUnquoted
    case custom(String)
}

public enum AppJsonExportStyle: String, Sendable, Equatable, CaseIterable {
    case jsonArray
    case ndjson
}

public enum AppExportFormat: Sendable, Equatable {
    case csv(mode: AppCsvExportMode, nullSentinel: AppCsvNullSentinel, includeHeader: Bool, delimiter: UInt8)
    case json(style: AppJsonExportStyle, preserveBigNumbersAsString: Bool)
}

public struct AppUnloadedCellLocator: Sendable, Equatable {
    public let rowIndex: UInt32
    public let columnOrdinal: UInt32
    public let columnName: String
    public let rowIdentity: AppRowIdentity
}

public enum AppExportScope: Sendable, Equatable {
    case selection(columns: [AppColumnMeta], rows: [AppTypedRow], unloadedLocators: [AppUnloadedCellLocator])
    case loadedBuffer(columns: [AppColumnMeta], rows: [AppTypedRow], isTruncated: Bool)
    case fullTableBrowse(connectionId: String, configRevision: UInt64, browseSpec: AppBrowseSpec)
    case fullConfirmedQuery(
        connectionId: String,
        configRevision: UInt64,
        database: String,
        schema: String?,
        confirmedSql: String
    )
}

public struct AppExportSpec: Sendable, Equatable {
    public let scope: AppExportScope
    public let format: AppExportFormat
    public let targetLabel: String

    public init(scope: AppExportScope, format: AppExportFormat, targetLabel: String) {
        self.scope = scope
        self.format = format
        self.targetLabel = targetLabel
    }
}

public struct AppExportPreviewSample: Sendable, Equatable {
    public let previewText: String
    public let warnings: [String]
}

public struct AppExportOutcome: Sendable, Equatable {
    public let taskId: String
    public let rowsWritten: UInt64
    public let bytesWritten: UInt64
    public let outputPath: String
    public let cancelled: Bool
}
