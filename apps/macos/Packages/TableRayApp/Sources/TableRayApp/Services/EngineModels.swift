import Foundation

public enum AppEngineKind: String, Sendable, Hashable, CaseIterable {
    case mysql = "MySQL"
    case postgres = "PostgreSQL"

    public var descriptor: AppDriverDescriptor {
        AppDriverDescriptorRegistry.descriptor(for: self)
    }

    public var defaultPort: UInt16 {
        descriptor.defaultPort
    }

    public var usesSchemaNamespace: Bool {
        descriptor.usesSchemaNamespace
    }

    public var defaultSchemaName: String? {
        descriptor.defaultSchemaName
    }

    public var requiresReconnectOnDatabaseSwitch: Bool {
        descriptor.requiresReconnectOnDatabaseSwitch
    }

    public var defaultDisableForeignKeyChecks: Bool {
        self == .mysql
    }

    public var shortLabel: String {
        switch self {
        case .mysql: "MySQL"
        case .postgres: "PG"
        }
    }
}

public enum AppSafetyProfile: String, Sendable, Hashable, CaseIterable {
    case standard = "常规"
    case protected = "受保护"
    case readOnlyGuard = "只读护栏"
}

public enum AppTlsPolicy: Sendable, Equatable {
    case verifyFull(customCaPem: String?)
    case verifyCa(customCaPem: String?)
    case requiredNoVerify
    case disabled
}

public enum AppSessionPurpose: String, Sendable, Hashable {
    case browse
    case query
    case metadata
    case apply
    case control
}

public enum AppObjectType: String, Sendable, Hashable {
    case table
    case view
    case index
    case routine
    case schema
}

public struct AppObjectIdentity: Sendable, Hashable, Identifiable {
    public let connectionId: String
    public let configRevision: UInt64
    public let accountContext: String
    public let database: String
    public let schema: String?
    public let objectType: AppObjectType
    public let objectName: String

    public var id: String {
        "\(connectionId)#\(configRevision):\(database).\(schema ?? "").\(objectName)"
    }

    public init(
        connectionId: String,
        configRevision: UInt64,
        accountContext: String,
        database: String,
        schema: String?,
        objectType: AppObjectType,
        objectName: String
    ) {
        self.connectionId = connectionId
        self.configRevision = configRevision
        self.accountContext = accountContext
        self.database = database
        self.schema = schema
        self.objectType = objectType
        self.objectName = objectName
    }
}

public enum AppTypedValue: Sendable, Equatable {
    case null
    case emptyString
    case unloaded(byteLen: UInt64, preview: String?)
    case dbDefault
    case int64(Int64)
    case uint64(UInt64)
    case decimal(raw: String, scale: UInt8)
    case text(String)
    case temporal(raw: String, precision: UInt8, tzContext: String)
    case blob(bytes: Data, totalLen: UInt64)
    case unknown(rawBytes: Data, dialectType: String)

    public var isUnloaded: Bool {
        if case .unloaded = self { return true }
        return false
    }
}

public struct AppNamedTypedValue: Sendable, Equatable {
    public let columnName: String
    public let value: AppTypedValue

    public init(columnName: String, value: AppTypedValue) {
        self.columnName = columnName
        self.value = value
    }
}

public struct AppRowIdentity: Sendable, Equatable {
    public let target: AppObjectIdentity
    public let pkValues: [AppNamedTypedValue]

    public init(target: AppObjectIdentity, pkValues: [AppNamedTypedValue]) {
        self.target = target
        self.pkValues = pkValues
    }
}

public struct AppColumnMeta: Sendable, Equatable, Identifiable {
    public let ordinal: UInt32
    public let name: String
    public let dialectType: String
    public let nullable: Bool

    public var id: UInt32 { ordinal }

    public init(ordinal: UInt32, name: String, dialectType: String, nullable: Bool) {
        self.ordinal = ordinal
        self.name = name
        self.dialectType = dialectType
        self.nullable = nullable
    }
}

public struct AppTypedRow: Sendable, Equatable {
    public let values: [AppTypedValue]

    public init(values: [AppTypedValue]) {
        self.values = values
    }
}

public struct AppTypedBatch: Sendable, Equatable {
    public let batchSeq: UInt64
    public let columns: [AppColumnMeta]
    public let rows: [AppTypedRow]
    public let approxBytes: UInt64
    public let isLast: Bool

    public init(
        batchSeq: UInt64,
        columns: [AppColumnMeta],
        rows: [AppTypedRow],
        approxBytes: UInt64,
        isLast: Bool
    ) {
        self.batchSeq = batchSeq
        self.columns = columns
        self.rows = rows
        self.approxBytes = approxBytes
        self.isLast = isLast
    }
}

public enum AppRunState: String, Sendable, Equatable {
    case queued
    case running
    case streaming
    case completed
    case truncated
    case failed
    case cancelRequested
    case cancelled
    case unknownAfterDisconnect

    public var isTerminal: Bool {
        switch self {
        case .completed, .truncated, .failed, .cancelled, .unknownAfterDisconnect:
            true
        case .queued, .running, .streaming, .cancelRequested:
            false
        }
    }
}

public struct AppRunEvent: Sendable, Equatable {
    public let sessionGen: UInt64
    public let runId: UInt64
    public let seq: UInt64
    public let state: AppRunState
    public let rowsRead: UInt64
    public let message: String?

    public init(
        sessionGen: UInt64,
        runId: UInt64,
        seq: UInt64,
        state: AppRunState,
        rowsRead: UInt64,
        message: String?
    ) {
        self.sessionGen = sessionGen
        self.runId = runId
        self.seq = seq
        self.state = state
        self.rowsRead = rowsRead
        self.message = message
    }
}

public struct AppSessionHandle: Sendable, Equatable {
    public let sessionId: UInt64
    public let sessionGen: UInt64
    public let engineKind: AppEngineKind
    public let purpose: AppSessionPurpose
    public let sessionTz: String
    public let backendId: String
}

public struct AppRunHandle: Sendable, Equatable {
    public let runId: UInt64
    public let sessionId: UInt64
    public let sessionGen: UInt64
}

public struct AppSessionConnectRequest: Sendable {
    public let connectionId: String
    public let configRevision: UInt64
    public let engineKind: AppEngineKind
    public let host: String
    public let port: UInt16
    public let username: String
    public let password: String
    public let database: String?
    public let schema: String?
    public let tlsPolicy: AppTlsPolicy
    public let sshPolicy: AppSshPolicy
    public let sshPassword: String?
    public let safetyProfile: AppSafetyProfile
    public let purpose: AppSessionPurpose

    public init(
        connectionId: String,
        configRevision: UInt64,
        engineKind: AppEngineKind,
        host: String,
        port: UInt16,
        username: String,
        password: String,
        database: String?,
        schema: String?,
        tlsPolicy: AppTlsPolicy,
        sshPolicy: AppSshPolicy = .none,
        sshPassword: String? = nil,
        safetyProfile: AppSafetyProfile,
        purpose: AppSessionPurpose
    ) {
        self.connectionId = connectionId
        self.configRevision = configRevision
        self.engineKind = engineKind
        self.host = host
        self.port = port
        self.username = username
        self.password = password
        self.database = database
        self.schema = schema
        self.tlsPolicy = tlsPolicy
        self.sshPolicy = sshPolicy
        self.sshPassword = sshPassword
        self.safetyProfile = safetyProfile
        self.purpose = purpose
    }
}

public struct AppEngineMetadata: Sendable, Equatable {
    public let engineVersion: String
    public let contractNamespace: String
    public let dataDir: String
    public let driverSummaries: [String]
    public let drivers: [AppDriverDescriptor]
}

public enum AppErrorCategory: String, Sendable, Equatable {
    case network
    case auth
    case permission
    case syntax
    case constraint
    case conflict
    case cancelled
    case `protocol`
    case unknownCommit
    case `internal`
}

public struct AppEngineError: Error, LocalizedError, Sendable, Equatable {
    public let category: AppErrorCategory
    public let uiDetail: String
    public let nextAction: String
    public let safeToRetry: Bool

    public var errorDescription: String? {
        if !uiDetail.isEmpty {
            return uiDetail
        }
        return nextAction.isEmpty ? nil : nextAction
    }

    public var recoverySuggestion: String? {
        nextAction.isEmpty ? nil : nextAction
    }

    public init(
        category: AppErrorCategory,
        uiDetail: String,
        nextAction: String,
        safeToRetry: Bool = false
    ) {
        self.category = category
        self.uiDetail = uiDetail
        self.nextAction = nextAction
        self.safeToRetry = safeToRetry
    }
}

public struct SyntheticBatchBenchReport: Sendable {
    public let rounds: Int
    public let firstBatchP50Ms: Double
    public let firstBatchP95Ms: Double
    public let firstBatchMaxMs: Double
    public let fullStreamP50Ms: Double
    public let fullStreamP95Ms: Double
}
