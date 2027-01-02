import Foundation

public enum AppEndpointKind: String, Sendable, Hashable, CaseIterable {
    case tcp = "TCP 网络"
    case localFile = "本地文件"
    case cloudHttp = "云端 HTTP"

    public var shortBadge: String {
        switch self {
        case .tcp: "TCP"
        case .localFile: "本地文件"
        case .cloudHttp: "HTTP"
        }
    }
}

public enum AppEngineCategory: String, Sendable, Hashable, CaseIterable, Identifiable {
    case relational = "关系型数据库"
    case embedded = "本地嵌入式"
    case analytical = "分析型与数仓"

    public var id: String { rawValue }

    public var shortTitle: String {
        switch self {
        case .relational: "关系型"
        case .embedded: "本地嵌入式"
        case .analytical: "分析与云原生"
        }
    }
}

public enum AppConnectionEndpoint: Sendable, Hashable {
    case tcp(
        host: String,
        port: UInt16,
        username: String,
        tlsPolicy: AppTlsPolicy,
        sshPolicy: AppSshPolicy,
        credentialRef: String?
    )
    case localFile(
        filePath: String,
        openReadOnly: Bool,
        createIfMissing: Bool,
        enableForeignKeys: Bool,
        busyTimeoutMs: UInt32
    )
    case cloudHttp(
        endpointUrl: String,
        username: String?,
        tlsPolicy: AppTlsPolicy,
        credentialRef: String?,
        extraParams: [String: String]
    )

    public var kind: AppEndpointKind {
        switch self {
        case .tcp: .tcp
        case .localFile: .localFile
        case .cloudHttp: .cloudHttp
        }
    }

    public var tlsPolicy: AppTlsPolicy {
        switch self {
        case let .tcp(_, _, _, tls, _, _), let .cloudHttp(_, _, tls, _, _): tls
        case .localFile: .disabled
        }
    }

    public var sshPolicy: AppSshPolicy {
        switch self {
        case let .tcp(_, _, _, _, ssh, _): ssh
        case .localFile, .cloudHttp: .none
        }
    }

    public var credentialRef: String? {
        switch self {
        case let .tcp(_, _, _, _, _, ref), let .cloudHttp(_, _, _, ref, _): ref
        case .localFile: nil
        }
    }

    public var isLocalHost: Bool {
        switch self {
        case let .tcp(host, _, _, _, _, _):
            let lower = host.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            return lower == "localhost" || lower == "127.0.0.1" || lower == "::1"
        case .localFile:
            return true
        case let .cloudHttp(url, _, _, _, _):
            let lower = url.lowercased()
            return lower.contains("://localhost")
                || lower.contains("://127.0.0.1")
                || lower.contains("://[::1]")
        }
    }

    public var summaryLabel: String {
        switch self {
        case let .tcp(host, port, _, _, _, _):
            return "\(host):\(String(port))"
        case let .localFile(filePath, openReadOnly, _, _, _):
            let parts = filePath.split(separator: "/").map(String.init)
            let short = parts.count > 2
                ? "…/\(parts[parts.count - 2])/\(parts[parts.count - 1])"
                : filePath
            return openReadOnly ? "\(short) · 只读" : short
        case let .cloudHttp(url, _, _, _, _):
            return url
        }
    }

    public func sanitized() -> Self {
        switch self {
        case let .tcp(host, port, username, tlsPolicy, sshPolicy, _):
            let strippedSsh: AppSshPolicy = switch sshPolicy {
            case .none: .none
            case let .openSsh(bHost, bPort, bUser, idFile, _):
                .openSsh(
                    bastionHost: bHost,
                    bastionPort: bPort,
                    bastionUser: bUser,
                    identityFile: idFile,
                    credentialRef: nil
                )
            }
            return .tcp(
                host: host,
                port: port,
                username: username,
                tlsPolicy: tlsPolicy,
                sshPolicy: strippedSsh,
                credentialRef: nil
            )
        case .localFile:
            return self
        case let .cloudHttp(url, user, tls, _, params):
            return .cloudHttp(
                endpointUrl: url,
                username: user,
                tlsPolicy: tls,
                credentialRef: nil,
                extraParams: params
            )
        }
    }

    public static func defaultEndpoint(for engineKind: AppEngineKind) -> Self {
        let entry = engineKind.catalogEntry
        switch entry.defaultEndpoint {
        case .tcp:
            return .tcp(
                host: "127.0.0.1",
                port: entry.defaultPort ?? 3306,
                username: "",
                tlsPolicy: .disabled,
                sshPolicy: .none,
                credentialRef: nil
            )
        case .localFile:
            return .localFile(
                filePath: "",
                openReadOnly: false,
                createIfMissing: false,
                enableForeignKeys: true,
                busyTimeoutMs: 5000
            )
        case .cloudHttp:
            let defaultUrl = engineKind == .clickhouse ? "http://127.0.0.1:8123" : "libsql://"
            let defaultUser = engineKind == .clickhouse ? "default" : nil
            return .cloudHttp(
                endpointUrl: defaultUrl,
                username: defaultUser,
                tlsPolicy: engineKind == .clickhouse ? .disabled : .verifyFull(customCaPem: nil),
                credentialRef: nil,
                extraParams: [:]
            )
        }
    }
}

public struct AppParsedConnectionUri: Sendable, Equatable {
    public let engineKind: AppEngineKind
    public let endpoint: AppConnectionEndpoint
    public let suggestedName: String
    public let defaultDatabase: String?
    public let password: String?

    public init(
        engineKind: AppEngineKind,
        endpoint: AppConnectionEndpoint,
        suggestedName: String,
        defaultDatabase: String?,
        password: String?
    ) {
        self.engineKind = engineKind
        self.endpoint = endpoint
        self.suggestedName = suggestedName
        self.defaultDatabase = defaultDatabase
        self.password = password
    }
}

public struct AppSessionConnectRequest: Sendable {
    public let connectionId: String
    public let configRevision: UInt64
    public let engineKind: AppEngineKind
    public let endpoint: AppConnectionEndpoint
    public let password: String
    public let database: String?
    public let schema: String?
    public let sshPassword: String?
    public let safetyProfile: AppSafetyProfile
    public let purpose: AppSessionPurpose
    public let timezonePolicy: String?

    public init(
        connectionId: String,
        configRevision: UInt64,
        engineKind: AppEngineKind,
        endpoint: AppConnectionEndpoint,
        password: String,
        database: String?,
        schema: String?,
        sshPassword: String? = nil,
        safetyProfile: AppSafetyProfile,
        purpose: AppSessionPurpose,
        timezonePolicy: String? = nil
    ) {
        self.connectionId = connectionId
        self.configRevision = configRevision
        self.engineKind = engineKind
        self.endpoint = endpoint
        self.password = password
        self.database = database
        self.schema = schema
        self.sshPassword = sshPassword
        self.safetyProfile = safetyProfile
        self.purpose = purpose
        self.timezonePolicy = timezonePolicy
    }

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
        purpose: AppSessionPurpose,
        timezonePolicy: String? = nil
    ) {
        self.connectionId = connectionId
        self.configRevision = configRevision
        self.engineKind = engineKind
        endpoint = .tcp(
            host: host,
            port: port,
            username: username,
            tlsPolicy: tlsPolicy,
            sshPolicy: sshPolicy,
            credentialRef: nil
        )
        self.password = password
        self.database = database
        self.schema = schema
        self.sshPassword = sshPassword
        self.safetyProfile = safetyProfile
        self.purpose = purpose
        self.timezonePolicy = timezonePolicy
    }
}
