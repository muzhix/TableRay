import Foundation

/// Convenience endpoint accessors and initializers for `AppConnectionProfile` and `AppProfileDraft`.
public extension AppConnectionProfile {
    var host: String {
        switch endpoint {
        case let .tcp(host, _, _, _, _, _): host
        case let .localFile(filePath, _, _, _, _): filePath
        case let .cloudHttp(url, _, _, _, _): url
        }
    }

    var port: UInt16 {
        switch endpoint {
        case let .tcp(_, port, _, _, _, _): port
        case .localFile: 0
        case .cloudHttp: engineKind.defaultPort
        }
    }

    var username: String {
        switch endpoint {
        case let .tcp(_, _, username, _, _, _): username
        case .localFile: "local"
        case let .cloudHttp(_, username, _, _, _): username ?? "token"
        }
    }

    var tlsPolicy: AppTlsPolicy { endpoint.tlsPolicy }
    var sshPolicy: AppSshPolicy { endpoint.sshPolicy }
    var credentialRef: String? { endpoint.credentialRef }
    var isLocalHost: Bool { endpoint.isLocalHost }

    var tlsWarningLabel: String? {
        guard endpoint.kind != .localFile else { return nil }
        switch tlsPolicy {
        case .verifyFull, .verifyCa: return nil
        case .requiredNoVerify: return "证书未校验"
        case .disabled:
            return sshPolicy.isEnabled ? "SSH 隧道加密，隧道内明文" : (isLocalHost ? nil : "明文传输")
        }
    }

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
        sshPolicy: AppSshPolicy = .none,
        credentialRef: String?,
        configRevision: UInt64,
        updatedAt: String
    ) {
        let endpointValue = AppConnectionEndpoint.tcp(
            host: host,
            port: port,
            username: username,
            tlsPolicy: tlsPolicy,
            sshPolicy: sshPolicy,
            credentialRef: credentialRef
        )
        self.init(
            connectionId: connectionId,
            name: name,
            groupName: groupName,
            environmentTag: environmentTag,
            safetyProfile: safetyProfile,
            engineKind: engineKind,
            endpoint: endpointValue,
            endpointSummary: endpointValue.summaryLabel,
            accountContext: "\(username)@\(host):\(String(port))",
            defaultDatabase: defaultDatabase,
            timezonePolicy: timezonePolicy,
            configRevision: configRevision,
            updatedAt: updatedAt
        )
    }
}

public extension AppProfileDraft {
    var host: String {
        get {
            if case let .tcp(host, _, _, _, _, _) = endpoint { return host }
            return ""
        }
        set {
            if case let .tcp(_, port, username, tls, ssh, ref) = endpoint {
                endpoint = .tcp(
                    host: newValue,
                    port: port,
                    username: username,
                    tlsPolicy: tls,
                    sshPolicy: ssh,
                    credentialRef: ref
                )
            }
        }
    }

    var port: UInt16 {
        get {
            if case let .tcp(_, port, _, _, _, _) = endpoint { return port }
            return engineKind.defaultPort
        }
        set {
            if case let .tcp(host, _, username, tls, ssh, ref) = endpoint {
                endpoint = .tcp(
                    host: host,
                    port: newValue,
                    username: username,
                    tlsPolicy: tls,
                    sshPolicy: ssh,
                    credentialRef: ref
                )
            }
        }
    }

    var username: String {
        get {
            switch endpoint {
            case let .tcp(_, _, username, _, _, _): username
            case let .cloudHttp(_, username, _, _, _): username ?? ""
            case .localFile: ""
            }
        }
        set {
            switch endpoint {
            case let .tcp(host, port, _, tls, ssh, ref):
                endpoint = .tcp(
                    host: host,
                    port: port,
                    username: newValue,
                    tlsPolicy: tls,
                    sshPolicy: ssh,
                    credentialRef: ref
                )
            case let .cloudHttp(url, _, tls, ref, params):
                let trimmed = newValue.trimmingCharacters(in: .whitespacesAndNewlines)
                endpoint = .cloudHttp(
                    endpointUrl: url,
                    username: trimmed.isEmpty ? nil : newValue,
                    tlsPolicy: tls,
                    credentialRef: ref,
                    extraParams: params
                )
            case .localFile:
                break
            }
        }
    }

    var tlsPolicy: AppTlsPolicy {
        get { endpoint.tlsPolicy }
        set {
            switch endpoint {
            case let .tcp(host, port, username, _, ssh, ref):
                endpoint = .tcp(
                    host: host,
                    port: port,
                    username: username,
                    tlsPolicy: newValue,
                    sshPolicy: ssh,
                    credentialRef: ref
                )
            case let .cloudHttp(url, username, _, ref, params):
                endpoint = .cloudHttp(
                    endpointUrl: url,
                    username: username,
                    tlsPolicy: newValue,
                    credentialRef: ref,
                    extraParams: params
                )
            case .localFile:
                break
            }
        }
    }

    var sshPolicy: AppSshPolicy {
        get { endpoint.sshPolicy }
        set {
            if case let .tcp(host, port, username, tls, _, ref) = endpoint {
                endpoint = .tcp(
                    host: host,
                    port: port,
                    username: username,
                    tlsPolicy: tls,
                    sshPolicy: newValue,
                    credentialRef: ref
                )
            }
        }
    }

    var credentialRef: String? {
        get { endpoint.credentialRef }
        set {
            switch endpoint {
            case let .tcp(host, port, username, tls, ssh, _):
                endpoint = .tcp(
                    host: host,
                    port: port,
                    username: username,
                    tlsPolicy: tls,
                    sshPolicy: ssh,
                    credentialRef: newValue
                )
            case let .cloudHttp(url, username, tls, _, params):
                endpoint = .cloudHttp(
                    endpointUrl: url,
                    username: username,
                    tlsPolicy: tls,
                    credentialRef: newValue,
                    extraParams: params
                )
            case .localFile:
                break
            }
        }
    }

    var filePath: String {
        get {
            if case let .localFile(path, _, _, _, _) = endpoint { return path }
            return ""
        }
        set {
            if case let .localFile(_, readOnly, create, foreignKeys, timeout) = endpoint {
                endpoint = .localFile(
                    filePath: newValue,
                    openReadOnly: readOnly,
                    createIfMissing: create,
                    enableForeignKeys: foreignKeys,
                    busyTimeoutMs: timeout
                )
            }
        }
    }

    var openReadOnly: Bool {
        get {
            if case let .localFile(_, readOnly, _, _, _) = endpoint { return readOnly }
            return false
        }
        set {
            if case let .localFile(path, _, create, foreignKeys, timeout) = endpoint {
                endpoint = .localFile(
                    filePath: path,
                    openReadOnly: newValue,
                    createIfMissing: create,
                    enableForeignKeys: foreignKeys,
                    busyTimeoutMs: timeout
                )
            }
        }
    }

    var createIfMissing: Bool {
        get {
            if case let .localFile(_, _, create, _, _) = endpoint { return create }
            return false
        }
        set {
            if case let .localFile(path, readOnly, _, foreignKeys, timeout) = endpoint {
                endpoint = .localFile(
                    filePath: path,
                    openReadOnly: readOnly,
                    createIfMissing: newValue,
                    enableForeignKeys: foreignKeys,
                    busyTimeoutMs: timeout
                )
            }
        }
    }

    var enableForeignKeys: Bool {
        get {
            if case let .localFile(_, _, _, foreignKeys, _) = endpoint { return foreignKeys }
            return true
        }
        set {
            if case let .localFile(path, readOnly, create, _, timeout) = endpoint {
                endpoint = .localFile(
                    filePath: path,
                    openReadOnly: readOnly,
                    createIfMissing: create,
                    enableForeignKeys: newValue,
                    busyTimeoutMs: timeout
                )
            }
        }
    }

    var busyTimeoutMs: UInt32 {
        get {
            if case let .localFile(_, _, _, _, timeout) = endpoint { return timeout }
            return 5000
        }
        set {
            if case let .localFile(path, readOnly, create, foreignKeys, _) = endpoint {
                endpoint = .localFile(
                    filePath: path,
                    openReadOnly: readOnly,
                    createIfMissing: create,
                    enableForeignKeys: foreignKeys,
                    busyTimeoutMs: newValue
                )
            }
        }
    }

    var endpointUrl: String {
        get {
            if case let .cloudHttp(url, _, _, _, _) = endpoint { return url }
            return ""
        }
        set {
            if case let .cloudHttp(_, user, tls, ref, params) = endpoint {
                endpoint = .cloudHttp(
                    endpointUrl: newValue,
                    username: user,
                    tlsPolicy: tls,
                    credentialRef: ref,
                    extraParams: params
                )
            }
        }
    }
}
