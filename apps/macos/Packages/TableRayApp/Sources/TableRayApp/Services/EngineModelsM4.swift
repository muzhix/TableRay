import Foundation

// MARK: - SSH Tunnel Policy (`S5` / `M4-02`)

public enum AppSshPolicy: Sendable, Hashable {
    case none
    case openSsh(
        bastionHost: String,
        bastionPort: UInt16,
        bastionUser: String,
        identityFile: String?,
        credentialRef: String?
    )

    public var isEnabled: Bool {
        if case .openSsh = self { return true }
        return false
    }

    public var credentialRef: String? {
        if case let .openSsh(_, _, _, _, ref) = self { return ref }
        return nil
    }
}

public extension AppConnectionProfile {
    init(
        connectionId: String,
        name: String,
        groupName: String,
        environmentTag: EnvironmentTag,
        safetyProfile: AppSafetyProfile,
        engineKind: AppEngineKind,
        host: String,
        port: UInt16,
        username: String,
        defaultDatabase: String?,
        timezonePolicy: String?,
        tlsPolicy: AppTlsPolicy,
        credentialRef: String?,
        configRevision: UInt64,
        updatedAt: String
    ) {
        self.init(
            connectionId: connectionId,
            name: name,
            groupName: groupName,
            environmentTag: environmentTag,
            safetyProfile: safetyProfile,
            engineKind: engineKind,
            host: host,
            port: port,
            username: username,
            defaultDatabase: defaultDatabase,
            timezonePolicy: timezonePolicy,
            tlsPolicy: tlsPolicy,
            sshPolicy: .none,
            credentialRef: credentialRef,
            configRevision: configRevision,
            updatedAt: updatedAt
        )
    }
}

// MARK: - CreateTable (`M4-03`)

public struct AppDraftCreateColumn: Sendable, Equatable, Identifiable {
    public let id: UUID
    public var name: String
    public var dataType: String
    public var nullable: Bool
    public var isPrimaryKey: Bool
    public var autoIncrementOrIdentity: Bool
    public var defaultValue: AppColumnDefaultKind
    public var comment: String?

    public init(
        id: UUID = UUID(),
        name: String = "",
        dataType: String = "varchar(64)",
        nullable: Bool = true,
        isPrimaryKey: Bool = false,
        autoIncrementOrIdentity: Bool = false,
        defaultValue: AppColumnDefaultKind = .none,
        comment: String? = nil
    ) {
        self.id = id
        self.name = name
        self.dataType = dataType
        self.nullable = nullable
        self.isPrimaryKey = isPrimaryKey
        self.autoIncrementOrIdentity = autoIncrementOrIdentity
        self.defaultValue = defaultValue
        self.comment = comment
    }

    public var isNotNullLocked: Bool {
        isPrimaryKey || autoIncrementOrIdentity
    }

    public var isNotNull: Bool {
        get { isNotNullLocked || !nullable }
        set { nullable = isNotNullLocked ? false : !newValue }
    }
}

public struct AppCreateTableDraft: Sendable, Equatable {
    public var target: AppObjectIdentity
    public var engineKind: AppEngineKind
    public var comment: String?
    public var engine: String?
    public var charset: String?
    public var collation: String?
    public var columns: [AppDraftCreateColumn]

    public init(
        target: AppObjectIdentity,
        engineKind: AppEngineKind,
        comment: String? = nil,
        engine: String? = nil,
        charset: String? = nil,
        collation: String? = nil,
        columns: [AppDraftCreateColumn] = []
    ) {
        self.target = target
        self.engineKind = engineKind
        self.comment = comment
        self.engine = engine
        self.charset = charset
        self.collation = collation
        self.columns = columns
    }
}

// MARK: - CSV Import (`M4-04`)

public enum AppImportConflictStrategy: String, Sendable, CaseIterable, Identifiable {
    case insertOnly = "仅插入（遇冲突立即停止）"
    case insertIgnore = "跳过重复行（INSERT IGNORE / ON CONFLICT DO NOTHING）"

    public var id: String { rawValue }
}

public struct AppCsvFormatOptions: Sendable, Equatable {
    public var delimiter: UInt8
    public var hasHeader: Bool
    public var nullSentinel: String?
    public var unquotedEmptyIsNull: Bool
    public var trimBom: Bool

    public init(
        delimiter: UInt8 = UInt8(ascii: ","),
        hasHeader: Bool = true,
        nullSentinel: String? = nil,
        unquotedEmptyIsNull: Bool = true,
        trimBom: Bool = true
    ) {
        self.delimiter = delimiter
        self.hasHeader = hasHeader
        self.nullSentinel = nullSentinel
        self.unquotedEmptyIsNull = unquotedEmptyIsNull
        self.trimBom = trimBom
    }
}

public struct AppImportColumnMapping: Sendable, Equatable, Identifiable {
    public let csvColumnIndex: UInt32
    public let csvHeaderName: String
    public var targetColumnName: String

    public var id: UInt32 { csvColumnIndex }

    public init(csvColumnIndex: UInt32, csvHeaderName: String, targetColumnName: String) {
        self.csvColumnIndex = csvColumnIndex
        self.csvHeaderName = csvHeaderName
        self.targetColumnName = targetColumnName
    }
}

public struct AppImportSpec: Sendable, Equatable {
    public var target: AppObjectIdentity
    public var csvPath: String
    public var format: AppCsvFormatOptions
    public var mappings: [AppImportColumnMapping]
    public var conflictStrategy: AppImportConflictStrategy
    public var batchSize: UInt32

    public init(
        target: AppObjectIdentity,
        csvPath: String,
        format: AppCsvFormatOptions = AppCsvFormatOptions(),
        mappings: [AppImportColumnMapping] = [],
        conflictStrategy: AppImportConflictStrategy = .insertOnly,
        batchSize: UInt32 = 500
    ) {
        self.target = target
        self.csvPath = csvPath
        self.format = format
        self.mappings = mappings
        self.conflictStrategy = conflictStrategy
        self.batchSize = batchSize
    }
}

public enum AppImportIssueKind: String, Sendable, Equatable {
    case columnCountMismatch = "列数不匹配"
    case nullInNotNullColumn = "非空列为 NULL"
    case typeParseError = "类型格式错误"
    case invalidUtf8 = "编码非法"
    case targetColumnReadOnly = "目标列只读"
    case missingRequiredTargetColumn = "缺少必填列"
}

public struct AppImportPrecheckIssue: Sendable, Equatable, Identifiable {
    public let id = UUID()
    public let csvLineNumber: UInt64
    public let columnName: String?
    public let kind: AppImportIssueKind
    public let message: String
}

public struct AppImportPrecheckReport: Sendable, Equatable {
    public let csvHeaders: [String]
    public let totalDataRows: UInt64
    public let validRows: UInt64
    public let issueCount: UInt64
    public let sampleIssues: [AppImportPrecheckIssue]
    public let previewRows: [[AppTypedValue]]
    public let canProceed: Bool
}

public enum AppImportOutcome: Sendable, Equatable {
    case succeeded(
        task: AppTaskJobRecord,
        receipt: AppExecutionReceiptRecord,
        committedBatches: UInt64,
        committedRows: UInt64
    )
    case failedPartial(
        task: AppTaskJobRecord,
        receipt: AppExecutionReceiptRecord,
        committedBatches: UInt64,
        committedRows: UInt64,
        failedBatchIndex: UInt64,
        failedCsvStartLine: UInt64,
        failedCsvEndLine: UInt64,
        remainingUnimportedRows: UInt64,
        resumeFromDataRowIndex: UInt64,
        errorMessage: String
    )
    case cancelled(
        task: AppTaskJobRecord,
        receipt: AppExecutionReceiptRecord,
        committedBatches: UInt64,
        committedRows: UInt64,
        remainingUnimportedRows: UInt64,
        resumeFromDataRowIndex: UInt64
    )
    case pendingVerification(
        task: AppTaskJobRecord,
        verification: AppVerificationItem,
        committedBatches: UInt64,
        committedRows: UInt64,
        uncertainBatchIndex: UInt64
    )
}

public struct AppRemainingCsvExportOutcome: Sendable, Equatable {
    public let outputPath: String
    public let exportedDataRows: UInt64
    public let bytesWritten: UInt64
}

// MARK: - ScriptRun (`M4-05`)

public struct AppScriptStatementOutcome: Sendable, Equatable, Identifiable {
    public let index: UInt32
    public let sqlPreview: String
    public let startLine: UInt32
    public let startCol: UInt32
    public let durationMs: UInt64
    public let affectedRows: UInt64?
    public let resultRowCount: UInt64?

    public var id: UInt32 { index }
}

public struct AppScriptFailedStatement: Sendable, Equatable {
    public let index: UInt32
    public let sqlPreview: String
    public let startLine: UInt32
    public let startCol: UInt32
    public let errorMessage: String
}

public struct AppScriptSkippedStatement: Sendable, Equatable, Identifiable {
    public let index: UInt32
    public let sqlPreview: String
    public let startLine: UInt32
    public let startCol: UInt32

    public var id: UInt32 { index }
}

public struct AppScriptRunReport: Sendable, Equatable {
    public let taskId: String
    public let totalStatements: UInt32
    public let executed: [AppScriptStatementOutcome]
    public let failed: AppScriptFailedStatement?
    public let skipped: [AppScriptSkippedStatement]
    public let cancelled: Bool
    public let unknownAfterDisconnect: Bool
    public let verificationId: String?
    public let finalTransactionState: AppTransactionState
    public let totalDurationMs: UInt64
}
