import Foundation

/// Persisted connection configuration returned by `EngineClient`.
public struct AppConnectionProfile: Sendable, Hashable, Identifiable {
    public let connectionId: String
    public let name: String
    public let groupName: String
    public let environmentTag: EnvironmentTag
    public let safetyProfile: AppSafetyProfile
    public let dialect: AppDialect
    public let host: String
    public let port: UInt16
    public let username: String
    public let defaultDatabase: String?
    public let timezonePolicy: String?
    public let tlsPolicy: AppTlsPolicy
    public let sshPolicy: AppSshPolicy
    public let credentialRef: String?
    public let configRevision: UInt64
    public let updatedAt: String

    public init(
        connectionId: String,
        name: String,
        groupName: String,
        environmentTag: EnvironmentTag,
        safetyProfile: AppSafetyProfile,
        dialect: AppDialect,
        host: String,
        port: UInt16,
        username: String,
        defaultDatabase: String?,
        timezonePolicy: String?,
        tlsPolicy: AppTlsPolicy,
        sshPolicy: AppSshPolicy = .none,
        credentialRef: String?,
        configRevision: UInt64,
        updatedAt: String
    ) {
        self.connectionId = connectionId
        self.name = name
        self.groupName = groupName
        self.environmentTag = environmentTag
        self.safetyProfile = safetyProfile
        self.dialect = dialect
        self.host = host
        self.port = port
        self.username = username
        self.defaultDatabase = defaultDatabase
        self.timezonePolicy = timezonePolicy
        self.tlsPolicy = tlsPolicy
        self.sshPolicy = sshPolicy
        self.credentialRef = credentialRef
        self.configRevision = configRevision
        self.updatedAt = updatedAt
    }

    public var id: String { connectionId }

    public var isLocalHost: Bool {
        let lower = host.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return lower == "localhost" || lower == "127.0.0.1" || lower == "::1"
    }

    public var tlsWarningLabel: String? {
        switch tlsPolicy {
        case .verifyFull, .verifyCa:
            return nil
        case .requiredNoVerify:
            return "证书未校验"
        case .disabled:
            if sshPolicy.isEnabled {
                return "SSH 隧道加密，隧道内明文"
            }
            return isLocalHost ? nil : "明文传输"
        }
    }
}

public extension AppTlsPolicy {
    var hashableKey: String {
        switch self {
        case let .verifyFull(pem): "verifyFull:\(pem ?? "")"
        case let .verifyCa(pem): "verifyCa:\(pem ?? "")"
        case .requiredNoVerify: "requiredNoVerify"
        case .disabled: "disabled"
        }
    }
}

extension AppTlsPolicy: Hashable {
    public func hash(into hasher: inout Hasher) {
        hasher.combine(hashableKey)
    }
}

/// Draft payload for creating or updating a `ConnectionProfile`.
public struct AppProfileDraft: Sendable, Equatable {
    public var connectionId: String?
    public var name: String
    public var groupName: String
    public var environmentTag: EnvironmentTag
    public var safetyProfile: AppSafetyProfile
    public var dialect: AppDialect
    public var host: String
    public var port: UInt16
    public var username: String
    public var defaultDatabase: String?
    public var timezonePolicy: String?
    public var tlsPolicy: AppTlsPolicy
    public var sshPolicy: AppSshPolicy
    public var credentialRef: String?

    public init(
        connectionId: String? = nil,
        name: String = "",
        groupName: String = "默认分组",
        environmentTag: EnvironmentTag = .dev,
        safetyProfile: AppSafetyProfile = .standard,
        dialect: AppDialect = .mysql84,
        host: String = "127.0.0.1",
        port: UInt16 = 3306,
        username: String = "",
        defaultDatabase: String? = nil,
        timezonePolicy: String? = nil,
        tlsPolicy: AppTlsPolicy = .disabled,
        sshPolicy: AppSshPolicy = .none,
        credentialRef: String? = nil
    ) {
        self.connectionId = connectionId
        self.name = name
        self.groupName = groupName
        self.environmentTag = environmentTag
        self.safetyProfile = safetyProfile
        self.dialect = dialect
        self.host = host
        self.port = port
        self.username = username
        self.defaultDatabase = defaultDatabase
        self.timezonePolicy = timezonePolicy
        self.tlsPolicy = tlsPolicy
        self.sshPolicy = sshPolicy
        self.credentialRef = credentialRef
    }
}

public struct AppSaveProfileResult: Sendable, Equatable {
    public let profile: AppConnectionProfile
    public let revisionIncremented: Bool
}

public enum AppCapabilityLevel: Sendable, Equatable {
    case unavailable(reason: String)
    case readOnly
    case planOnly
    case executable
    case verifiable
}

public struct AppCapabilityMatrix: Sendable, Equatable {
    public let dialect: AppDialect
    public let serverVersion: String
    public let baselineVerified: Bool
    public let accountContext: String
    public let safetyProfile: AppSafetyProfile
    public let serverReadOnlyEnforced: Bool
    public let browseData: AppCapabilityLevel
    public let executeQuery: AppCapabilityLevel
    public let rowEdit: AppCapabilityLevel
    public let singleTableDdl: AppCapabilityLevel
    public let crossEnvCompare: AppCapabilityLevel
    public let exportData: AppCapabilityLevel
    public let importData: AppCapabilityLevel
}

public enum AppConnectionTestFailureKind: String, Sendable, Equatable {
    case network = "网络不可达"
    case tlsVerification = "TLS 证书或主机名校验失败"
    case sshHostKey = "SSH 主机密钥变更阻断"
    case auth = "认证凭据错误"
    case permission = "账号权限不足"
}

public struct AppConnectionTestResult: Sendable, Equatable {
    public let isOk: Bool
    public let failureKind: AppConnectionTestFailureKind?
    public let serverVersion: String?
    public let baselineVerified: Bool
    public let tlsActive: Bool
    public let sessionTz: String?
    public let accountContext: String?
    public let summary: String
    public let nextAction: String
}

public struct AppDatabaseEntry: Sendable, Hashable, Identifiable {
    public let name: String
    public let isSystem: Bool
    public let accessible: Bool

    public var id: String { name }
}

public struct AppSchemaNamespaceEntry: Sendable, Hashable, Identifiable {
    public let name: String
    public let isSystem: Bool
    public let isDefault: Bool

    public var id: String { name }
}

public struct AppObjectSummary: Sendable, Hashable, Identifiable {
    public let identity: AppObjectIdentity
    public let estimatedRows: UInt64?
    public let comment: String?
    public let isAccessible: Bool

    public var id: String { identity.id }
}

public struct AppTableKeyInfo: Sendable, Equatable {
    public let primaryKeyColumns: [String]
    public let columns: [AppColumnMeta]
    public let isPartitionedParent: Bool
    public let isForeignTable: Bool
}

public enum AppFilterOperator: String, Sendable, CaseIterable, Identifiable {
    case equal = "="
    case notEqual = "!="
    case lessThan = "<"
    case lessThanOrEqual = "<="
    case greaterThan = ">"
    case greaterThanOrEqual = ">="
    case like = "LIKE"
    case ilike = "ILIKE"
    case isNull = "IS NULL"
    case isNotNull = "IS NOT NULL"

    public var id: String { rawValue }
    public var requiresValue: Bool {
        self != .isNull && self != .isNotNull
    }
}

public struct AppFilterCondition: Sendable, Equatable, Identifiable {
    public let id: UUID
    public var columnName: String
    public var filterOp: AppFilterOperator
    public var value: AppTypedValue?

    public init(id: UUID = UUID(), columnName: String, filterOp: AppFilterOperator, value: AppTypedValue?) {
        self.id = id
        self.columnName = columnName
        self.filterOp = filterOp
        self.value = value
    }
}

public struct AppSortSpec: Sendable, Equatable {
    public let columnName: String
    public let ascending: Bool

    public init(columnName: String, ascending: Bool) {
        self.columnName = columnName
        self.ascending = ascending
    }
}

public struct AppBrowseSpec: Sendable, Equatable {
    public let target: AppObjectIdentity
    public let filters: [AppFilterCondition]
    public let sorts: [AppSortSpec]
    public let pageSize: UInt32
    public let pageOffset: UInt64
    public let cursorPkValues: [AppNamedTypedValue]?

    public init(
        target: AppObjectIdentity,
        filters: [AppFilterCondition] = [],
        sorts: [AppSortSpec] = [],
        pageSize: UInt32 = 200,
        pageOffset: UInt64 = 0,
        cursorPkValues: [AppNamedTypedValue]? = nil
    ) {
        self.target = target
        self.filters = filters
        self.sorts = sorts
        self.pageSize = pageSize
        self.pageOffset = pageOffset
        self.cursorPkValues = cursorPkValues
    }
}

public enum AppPaginationStability: Sendable, Equatable {
    case stablePrimaryKey(pkColumns: [String])
    case unstableNoPrimaryKey(notice: String)
}

public struct AppBrowsePageResult: Sendable, Equatable {
    public let columns: [AppColumnMeta]
    public let rows: [AppTypedRow]
    public let pkColumns: [String]
    public let stability: AppPaginationStability
    public let hasNext: Bool
    public let hasPrev: Bool
    public let pageOffset: UInt64
    public let sessionTz: String
}

public enum AppExecScope: Sendable, Equatable {
    case selection(startByte: UInt64, endByte: UInt64)
    case currentStatement(cursorByte: UInt64)
    case allStatements
}

public enum AppTransactionState: String, Sendable, Equatable {
    case autoCommit = "自动提交"
    case inTransaction = "活动事务"
    case inTransactionAborted = "事务已中止"
    case unknown = "事务态未知"

    public var isActiveOrAborted: Bool {
        self == .inTransaction || self == .inTransactionAborted
    }
}

public struct AppServerWarning: Sendable, Equatable, Identifiable {
    public let id = UUID()
    public let level: String
    public let code: UInt32?
    public let message: String
}

public struct AppResultSetSummary: Sendable, Equatable, Identifiable {
    public let resultSetIndex: UInt32
    public let statementIndex: UInt32
    public let statementStartLine: UInt32
    public let statementStartCol: UInt32
    public let columns: [AppColumnMeta]
    public let rows: [AppTypedRow]
    public let rowsAffected: UInt64?
    public let truncated: Bool
    public let warnings: [AppServerWarning]

    public var id: UInt32 { resultSetIndex }
}

public struct AppMultiResultExecutionReport: Sendable, Equatable {
    public let resultSets: [AppResultSetSummary]
    public let failedStatementIndex: UInt32?
    public let failedLine: UInt32?
    public let failedColumn: UInt32?
    public let errorMessage: String?
    public let errorNextAction: String?
    public let errorSqlstate: String?
    public let transactionState: AppTransactionState
    public let currentDatabase: String?
    public let currentSearchPath: String?
    public let durationMs: UInt64
    public let disconnectedUnknown: Bool
    public let createdVerificationId: String?
}

public struct AppSessionStatusSnapshot: Sendable, Equatable {
    public let sessionId: UInt64
    public let sessionGen: UInt64
    public let dialect: AppDialect
    public let purpose: AppSessionPurpose
    public let transactionState: AppTransactionState
    public let currentDatabase: String?
    public let currentSearchPath: String?
    public let sessionTz: String
    public let disconnectedTransactionLost: Bool
}

public struct AppWorkspaceLayoutRecord: Sendable, Equatable {
    public let workspaceId: String
    public let connectionId: String
    public let openDocumentsJson: String
    public let tableViewPrefsJson: String
    public let panelGeometryJson: String
    public let updatedAt: String
}

public struct AppQueryHistoryEntry: Sendable, Equatable, Identifiable {
    public let historyId: String
    public let connectionId: String
    public let databaseName: String
    public let schemaName: String?
    public let sqlText: String
    public let executionStatus: String
    public let durationMs: UInt64
    public let rowCount: UInt64?
    public let errorSummary: String?
    public let verificationId: String?
    public let executedAt: String

    public var id: String { historyId }

    public init(
        historyId: String,
        connectionId: String,
        databaseName: String,
        schemaName: String? = nil,
        sqlText: String,
        executionStatus: String,
        durationMs: UInt64,
        rowCount: UInt64? = nil,
        errorSummary: String? = nil,
        verificationId: String? = nil,
        executedAt: String
    ) {
        self.historyId = historyId
        self.connectionId = connectionId
        self.databaseName = databaseName
        self.schemaName = schemaName
        self.sqlText = sqlText
        self.executionStatus = executionStatus
        self.durationMs = durationMs
        self.rowCount = rowCount
        self.errorSummary = errorSummary
        self.verificationId = verificationId
        self.executedAt = executedAt
    }
}

public enum AppVerificationScope: Sendable, Equatable {
    case object(target: AppObjectIdentity)
    case database(connectionId: String, database: String)
}

public struct AppVerificationItem: Sendable, Equatable, Identifiable {
    public let verificationId: String
    public let sourceRefId: String
    public let scope: AppVerificationScope
    public let expectedSummaryJson: String
    public let resolutionNote: String?
    public let createdAt: String
    public let resolvedAt: String?

    public var id: String { verificationId }
}
