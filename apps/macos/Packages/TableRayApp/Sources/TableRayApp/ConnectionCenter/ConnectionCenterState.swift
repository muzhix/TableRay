import Foundation

/// Sidebar filter scope in the Connection Center launcher.
public enum ConnectionHubFilter: Hashable, Sendable {
    case all
    case recent
    case group(String)
}

/// Two-step creation state machine inside the single modal New Connection sheet (`ADR-0015`).
public enum ConnectionCreationStep: Equatable, Sendable {
    case selectEngine
    case configure(engineKind: AppEngineKind)
}

/// Modal sheet identity for creating (two-step), editing, or duplicating a `ConnectionProfile`.
public enum ConnectionEditorSheet: Identifiable, Equatable, Sendable {
    case create(step: ConnectionCreationStep)
    case edit(profileId: String)
    case duplicate(sourceProfileId: String)

    public var id: String {
        switch self {
        case .create: "create"
        case let .edit(profileId): "edit:\(profileId)"
        case let .duplicate(sourceId): "duplicate:\(sourceId)"
        }
    }
}

/// Guard evaluation result before deleting a persisted `ConnectionProfile`.
public enum ConnectionDeleteGuardDecision: Equatable, Sendable {
    case blockedByOpenWorkspaces(count: Int)
    case requireConfirmation(requiresElevatedWarning: Bool)
}

/// Latest connectivity probe status tracked per `connectionId` inside the Connection Center.
public enum ConnectionProbeStatus: Equatable, Sendable {
    case testing
    case succeeded(serverVersion: String?)
    case failed(kind: AppConnectionTestFailureKind?, summary: String)

    public var isFailureWarningTone: Bool {
        if case .failed(.permission, _) = self {
            return true
        }
        return false
    }

    public var shortLabel: String {
        switch self {
        case .testing:
            "校验中…"
        case let .succeeded(version):
            version.map { "已连通 · \($0)" } ?? "已连通"
        case let .failed(kind, _):
            kind?.rawValue ?? "校验失败"
        }
    }
}

/// Visual tone for the bottom inline status bar in `ConnectionCenterView`.
public enum ConnectionFeedbackTone: Equatable, Sendable {
    case neutral
    case testing
    case success
    case warning
    case error
}

/// Structured bottom feedback banner model.
public struct ConnectionFeedbackBanner: Equatable, Sendable {
    public let tone: ConnectionFeedbackTone
    public let message: String

    public init(tone: ConnectionFeedbackTone, message: String) {
        self.tone = tone
        self.message = message
    }
}

/// Pure formatting, validation, filtering, and guard helpers for `ConnectionCenterView` & `ConnectionFormView`.
public enum ConnectionFormHelper {
    /// Strips non-ASCII-digit characters (including locale grouping commas) and validates port range `1...65535`.
    public static func sanitizePortInput(_ raw: String) -> (text: String, port: UInt16?) {
        let digitsOnly = String(raw.filter { $0.isASCII && $0.isNumber }.prefix(5))
        guard !digitsOnly.isEmpty, let value = Int(digitsOnly), (1 ... 65535).contains(value) else {
            return (digitsOnly, nil)
        }
        return (digitsOnly, UInt16(value))
    }

    /// Formats a dialect + host:port endpoint string without locale thousands separators.
    public static func formatEndpoint(dialect: AppEngineKind, host: String, port: UInt16) -> String {
        "\(dialect.rawValue) · \(host):\(String(port))"
    }

    /// Formats a polymorphic `AppConnectionProfile` endpoint summary for cards and confirmation dialogs.
    public static func formatProfileEndpoint(_ profile: AppConnectionProfile) -> String {
        "\(profile.engineKind.rawValue) · \(profile.endpointSummary)"
    }

    /// Computes up to 3 most frequently used enabled engines from persisted profiles for Step 1 shortcuts.
    public static func frequentEngines(
        from profiles: [AppConnectionProfile],
        catalog: [AppEngineCatalogEntry]
    ) -> [AppEngineKind] {
        guard !profiles.isEmpty else { return [] }
        let enabledSet = Set(catalog.filter(\.isCompiledEnabled).map(\.engineKind))
        var counts: [AppEngineKind: Int] = [:]
        for profile in profiles where enabledSet.contains(profile.engineKind) {
            counts[profile.engineKind, default: 0] += 1
        }
        return counts
            .sorted { lhs, rhs in
                if lhs.value != rhs.value { return lhs.value > rhs.value }
                return lhs.key.rawValue < rhs.key.rawValue
            }
            .prefix(3)
            .map(\.key)
    }

    /// Smart field preservation when switching engines between Step 1 and Step 2 in creation flow (`ADR-0015`).
    public static func applyEngineSelection(
        _ nextEngine: AppEngineKind,
        to existingDraft: AppProfileDraft,
        preserveGeneralFields: Bool
    ) -> AppProfileDraft {
        let oldEngine = existingDraft.engineKind
        let nextDefaultEndpoint = AppConnectionEndpoint.defaultEndpoint(for: nextEngine)
        let canKeepTcp = preserveGeneralFields
            && existingDraft.endpoint.kind == .tcp
            && nextDefaultEndpoint.kind == .tcp
        var resolvedEndpoint = nextDefaultEndpoint
        if canKeepTcp, case let .tcp(host, port, user, tls, ssh, ref) = existingDraft.endpoint {
            resolvedEndpoint = .tcp(
                host: host,
                port: port == oldEngine.defaultPort ? nextEngine.defaultPort : port,
                username: user,
                tlsPolicy: tls,
                sshPolicy: ssh,
                credentialRef: ref
            )
        }

        return AppProfileDraft(
            connectionId: nil,
            name: preserveGeneralFields ? existingDraft.name : "",
            groupName: preserveGeneralFields ? existingDraft.groupName : "默认分组",
            environmentTag: preserveGeneralFields ? existingDraft.environmentTag : .dev,
            safetyProfile: preserveGeneralFields ? existingDraft.safetyProfile : .standard,
            engineKind: nextEngine,
            endpoint: resolvedEndpoint,
            defaultDatabase: preserveGeneralFields && existingDraft.endpoint.kind == nextDefaultEndpoint.kind
                ? existingDraft.defaultDatabase
                : nil,
            timezonePolicy: preserveGeneralFields && nextEngine.catalogEntry.supportsTimezonePolicy
                ? existingDraft.timezonePolicy
                : nil
        )
    }

    /// Builds a pre-filled `AppProfileDraft` from a parsed connection URI (`ADR-0015`).
    public static func makeDraft(from parsed: AppParsedConnectionUri) -> AppProfileDraft {
        AppProfileDraft(
            connectionId: nil,
            name: parsed.suggestedName,
            groupName: "默认分组",
            environmentTag: .dev,
            safetyProfile: .standard,
            engineKind: parsed.engineKind,
            endpoint: parsed.endpoint,
            defaultDatabase: parsed.defaultDatabase,
            timezonePolicy: nil
        )
    }

    /// Returns the canonical preset `EnvironmentTag` for a given `EnvironmentTone`.
    public static func environmentTag(for tone: EnvironmentTone) -> EnvironmentTag {
        switch tone {
        case .dev: .dev
        case .test: .test
        case .staging: .staging
        case .prod: .prod
        }
    }

    /// Checks whether a host string points to the local loopback interface.
    public static func isLocalHost(_ host: String) -> Bool {
        let lower = host.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return lower == "localhost" || lower == "127.0.0.1" || lower == "::1"
    }

    /// Normalizes a profile's group name, falling back to `"默认分组"` when empty.
    public static func normalizedGroupName(for profile: AppConnectionProfile) -> String {
        let trimmed = profile.groupName.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? "默认分组" : trimmed
    }

    /// Filters and orders profiles for the launcher list based on sidebar scope, recent history, and search text.
    public static func filterProfiles(
        _ profiles: [AppConnectionProfile],
        scope: ConnectionHubFilter,
        recentIds: [String],
        searchText: String
    ) -> [AppConnectionProfile] {
        let scoped: [AppConnectionProfile] = switch scope {
        case .all:
            profiles
        case .recent:
            recentIds.compactMap { id in
                profiles.first { $0.connectionId == id }
            }
        case let .group(groupName):
            profiles.filter { normalizedGroupName(for: $0) == groupName }
        }

        let query = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !query.isEmpty else { return scoped }
        return scoped.filter { profile in
            profile.name.lowercased().contains(query)
                || profile.host.lowercased().contains(query)
                || profile.endpointSummary.lowercased().contains(query)
                || normalizedGroupName(for: profile).lowercased().contains(query)
                || profile.environmentTag.name.lowercased().contains(query)
                || profile.engineKind.rawValue.lowercased().contains(query)
                || profile.engineKind.shortLabel.lowercased().contains(query)
                || (profile.defaultDatabase?.lowercased().contains(query) ?? false)
        }
    }

    /// Evaluates whether a profile can proceed to deletion confirmation or must wait for open workspaces to close.
    public static func evaluateDeleteGuard(
        for profile: AppConnectionProfile,
        openWorkspaceCount: Int
    ) -> ConnectionDeleteGuardDecision {
        if openWorkspaceCount > 0 {
            return .blockedByOpenWorkspaces(count: openWorkspaceCount)
        }
        return .requireConfirmation(requiresElevatedWarning: profile.safetyProfile != .standard)
    }

    /// Creates an editable `AppProfileDraft` populated from an existing persisted profile.
    public static func makeDraft(from profile: AppConnectionProfile) -> AppProfileDraft {
        AppProfileDraft(
            connectionId: profile.connectionId,
            name: profile.name,
            groupName: profile.groupName,
            environmentTag: profile.environmentTag,
            safetyProfile: profile.safetyProfile,
            engineKind: profile.engineKind,
            endpoint: profile.endpoint,
            defaultDatabase: profile.defaultDatabase,
            timezonePolicy: profile.timezonePolicy
        )
    }

    /// Creates a new unsaved duplicate draft without copying the original Keychain credential reference.
    public static func makeDuplicateDraft(from profile: AppConnectionProfile) -> AppProfileDraft {
        AppProfileDraft(
            connectionId: nil,
            name: "\(profile.name) 副本",
            groupName: profile.groupName,
            environmentTag: profile.environmentTag,
            safetyProfile: profile.safetyProfile,
            engineKind: profile.engineKind,
            endpoint: profile.endpoint.sanitized(),
            defaultDatabase: profile.defaultDatabase,
            timezonePolicy: profile.timezonePolicy
        )
    }

    /// Resolves the password for an explicit network action (`testConnection` or `openWorkspace`),
    /// reading Keychain lazily only when no replacement password was typed in the form.
    public static func resolveActionPassword(
        typedPassword: String,
        credentialRef: String?,
        keychain: any KeychainStoring
    ) throws -> String {
        if !typedPassword.isEmpty {
            return typedPassword
        }
        guard let credentialRef, !credentialRef.isEmpty else {
            return ""
        }
        return try keychain.loadSecret(forAccount: credentialRef) ?? ""
    }

    /// Builds a diagnostic `AppConnectionTestResult` when macOS Keychain access fails or is denied.
    public static func keychainFailureTestResult(_ error: Error) -> AppConnectionTestResult {
        AppConnectionTestResult(
            isOk: false,
            failureKind: .auth,
            serverVersion: nil,
            baselineVerified: false,
            tlsActive: false,
            sessionTz: nil,
            accountContext: nil,
            summary: error.localizedDescription,
            nextAction: "请在系统钥匙串弹窗点击“始终允许”，或在密码框重新输入密码保存后重试。"
        )
    }

    /// Builds a metadata probe request from the current form draft and resolved password.
    public static func makeProbeRequest(
        draft: AppProfileDraft,
        password: String,
        sshPassword: String? = nil
    ) -> AppSessionConnectRequest {
        let trimmedEndpoint: AppConnectionEndpoint = switch draft.endpoint {
        case let .tcp(host, port, username, tls, ssh, ref):
            .tcp(
                host: host.trimmingCharacters(in: .whitespacesAndNewlines),
                port: port,
                username: username.trimmingCharacters(in: .whitespacesAndNewlines),
                tlsPolicy: tls,
                sshPolicy: ssh,
                credentialRef: ref
            )
        case let .localFile(path, readOnly, create, foreignKeys, timeout):
            .localFile(
                filePath: path.trimmingCharacters(in: .whitespacesAndNewlines),
                openReadOnly: draft.safetyProfile == .readOnlyGuard ? true : readOnly,
                createIfMissing: draft.safetyProfile == .readOnlyGuard ? false : create,
                enableForeignKeys: foreignKeys,
                busyTimeoutMs: timeout
            )
        case let .cloudHttp(url, user, tls, ref, params):
            .cloudHttp(
                endpointUrl: url.trimmingCharacters(in: .whitespacesAndNewlines),
                username: user?.trimmingCharacters(in: .whitespacesAndNewlines),
                tlsPolicy: tls,
                credentialRef: ref,
                extraParams: params
            )
        }
        return AppSessionConnectRequest(
            connectionId: draft.connectionId ?? "conn_probe",
            configRevision: 1,
            engineKind: draft.engineKind,
            endpoint: trimmedEndpoint,
            password: password,
            database: draft.defaultDatabase,
            schema: nil,
            sshPassword: sshPassword,
            safetyProfile: draft.safetyProfile,
            purpose: .metadata,
            timezonePolicy: draft.timezonePolicy
        )
    }
}
