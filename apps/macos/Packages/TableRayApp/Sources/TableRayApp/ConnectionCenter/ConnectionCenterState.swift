import Foundation

/// Explicit detail-pane mode for `ConnectionCenterView` (decoupled from `draft.name` emptiness).
public enum ConnectionDetailMode: Sendable, Equatable {
    case welcome
    case editingNew
    case editingExisting(String)
}

/// Pure formatting, validation, and navigation helpers for `ConnectionCenterView` & `ConnectionFormView`.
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
    public static func formatEndpoint(dialect: AppDialect, host: String, port: UInt16) -> String {
        "\(dialect.rawValue) · \(host):\(String(port))"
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

    /// Computes the next detail mode after closing/canceling a new draft.
    public static func modeAfterCancelingNewDraft(
        previousProfileId: String?,
        availableProfileIds: [String]
    ) -> ConnectionDetailMode {
        if let prevId = previousProfileId, availableProfileIds.contains(prevId) {
            return .editingExisting(prevId)
        }
        return .welcome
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
    public static func makeProbeRequest(draft: AppProfileDraft, password: String) -> AppSessionConnectRequest {
        AppSessionConnectRequest(
            connectionId: draft.connectionId ?? "conn_probe",
            configRevision: 1,
            dialect: draft.dialect,
            host: draft.host.trimmingCharacters(in: .whitespacesAndNewlines),
            port: draft.port,
            username: draft.username.trimmingCharacters(in: .whitespacesAndNewlines),
            password: password,
            database: draft.defaultDatabase,
            schema: nil,
            tlsPolicy: draft.tlsPolicy,
            safetyProfile: draft.safetyProfile,
            purpose: .metadata
        )
    }

    /// Reconciles the detail mode after reloading persisted profiles without kicking an active new draft to Welcome.
    public static func reconcileModeOnReload(
        currentMode: ConnectionDetailMode,
        hasInitialized: Bool,
        availableProfileIds: [String]
    ) -> ConnectionDetailMode {
        switch currentMode {
        case .editingNew:
            return .editingNew
        case let .editingExisting(existingId):
            if availableProfileIds.contains(existingId) {
                return .editingExisting(existingId)
            }
            if let first = availableProfileIds.first {
                return .editingExisting(first)
            }
            return .welcome
        case .welcome:
            if !hasInitialized, let first = availableProfileIds.first {
                return .editingExisting(first)
            }
            return .welcome
        }
    }
}
