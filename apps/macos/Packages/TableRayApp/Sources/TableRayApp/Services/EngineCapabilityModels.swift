import Foundation

public enum AppSupportTier: String, Sendable, Hashable, CaseIterable {
    case tier1Verified = "已验证基线"
    case tier2CompatibleDegraded = "兼容模式"
    case tier3ReadOnlyFallback = "只读兜底"

    public var symbolName: String {
        switch self {
        case .tier1Verified: "checkmark.seal.fill"
        case .tier2CompatibleDegraded: "exclamationmark.triangle.fill"
        case .tier3ReadOnlyFallback: "eye.fill"
        }
    }

    public var badgeLabel: String {
        switch self {
        case .tier1Verified: "已验证基线"
        case .tier2CompatibleDegraded: "兼容降级"
        case .tier3ReadOnlyFallback: "只读兜底"
        }
    }
}

public struct AppServerVersion: Sendable, Equatable, Hashable {
    public let major: UInt32
    public let minor: UInt32
    public let patch: UInt32
    public let raw: String
    public let flavorCode: String
    public let flavorLabel: String

    public init(
        major: UInt32,
        minor: UInt32,
        patch: UInt32,
        raw: String,
        flavorCode: String,
        flavorLabel: String
    ) {
        self.major = major
        self.minor = minor
        self.patch = patch
        self.raw = raw
        self.flavorCode = flavorCode
        self.flavorLabel = flavorLabel
    }

    public var shortVersion: String {
        if flavorCode == "postgres_official", major >= 10, minor == 0 {
            return "\(major).\(patch)"
        }
        return "\(major).\(minor).\(patch)"
    }
}

public enum AppCapabilityLevel: Sendable, Equatable {
    case unavailable(reason: String)
    case readOnly
    case planOnly
    case executable
    case verifiable

    public var isExecutableOrVerifiable: Bool {
        self == .executable || self == .verifiable
    }

    public var allowsDdlDraft: Bool {
        self == .planOnly || self == .executable || self == .verifiable
    }

    public var unavailableReason: String? {
        if case let .unavailable(reason) = self { return reason }
        return nil
    }

    public var displayLabel: String {
        switch self {
        case .unavailable: "不可用"
        case .readOnly: "仅只读"
        case .planOnly: "仅预览 / 导出计划"
        case .executable: "可执行"
        case .verifiable: "可控写入与复核"
        }
    }
}

public struct AppCapabilityMatrix: Sendable, Equatable {
    public let engineKind: AppEngineKind
    public let serverVersion: String
    public let parsedVersion: AppServerVersion?
    public let serverFlavorLabel: String
    public let supportTier: AppSupportTier
    public let degradedReasons: [String]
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

    public init(
        engineKind: AppEngineKind,
        serverVersion: String,
        parsedVersion: AppServerVersion? = nil,
        serverFlavorLabel: String? = nil,
        supportTier: AppSupportTier = .tier1Verified,
        degradedReasons: [String] = [],
        baselineVerified: Bool = true,
        accountContext: String,
        safetyProfile: AppSafetyProfile,
        serverReadOnlyEnforced: Bool,
        browseData: AppCapabilityLevel,
        executeQuery: AppCapabilityLevel,
        rowEdit: AppCapabilityLevel,
        singleTableDdl: AppCapabilityLevel,
        crossEnvCompare: AppCapabilityLevel,
        exportData: AppCapabilityLevel,
        importData: AppCapabilityLevel
    ) {
        self.engineKind = engineKind
        self.serverVersion = serverVersion
        self.parsedVersion = parsedVersion
        self.serverFlavorLabel = serverFlavorLabel ?? engineKind.rawValue
        self.supportTier = supportTier
        self.degradedReasons = degradedReasons
        self.baselineVerified = baselineVerified
        self.accountContext = accountContext
        self.safetyProfile = safetyProfile
        self.serverReadOnlyEnforced = serverReadOnlyEnforced
        self.browseData = browseData
        self.executeQuery = executeQuery
        self.rowEdit = rowEdit
        self.singleTableDdl = singleTableDdl
        self.crossEnvCompare = crossEnvCompare
        self.exportData = exportData
        self.importData = importData
    }

    public var isDegradedMode: Bool {
        supportTier != .tier1Verified
    }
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
    public let supportTier: AppSupportTier?
    public let serverFlavorLabel: String?
    public let degradedReasons: [String]
    public let tlsActive: Bool
    public let sessionTz: String?
    public let accountContext: String?
    public let summary: String
    public let nextAction: String

    public init(
        isOk: Bool,
        failureKind: AppConnectionTestFailureKind?,
        serverVersion: String?,
        baselineVerified: Bool,
        supportTier: AppSupportTier? = nil,
        serverFlavorLabel: String? = nil,
        degradedReasons: [String] = [],
        tlsActive: Bool,
        sessionTz: String?,
        accountContext: String?,
        summary: String,
        nextAction: String
    ) {
        self.isOk = isOk
        self.failureKind = failureKind
        self.serverVersion = serverVersion
        self.baselineVerified = baselineVerified
        self.supportTier = supportTier
        self.serverFlavorLabel = serverFlavorLabel
        self.degradedReasons = degradedReasons
        self.tlsActive = tlsActive
        self.sessionTz = sessionTz
        self.accountContext = accountContext
        self.summary = summary
        self.nextAction = nextAction
    }
}
