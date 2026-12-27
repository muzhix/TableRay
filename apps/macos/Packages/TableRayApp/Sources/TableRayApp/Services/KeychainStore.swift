import Foundation
import Security

/// Error raised when accessing TableRay's channel-isolated Keychain service.
public enum KeychainStoreError: Error, Sendable, Equatable, LocalizedError {
    case encodingFailed
    case osStatus(Int32)

    /// True when macOS Keychain denied or cancelled authorization (common after rebuilding an unsigned local app).
    public var isAuthorizationDenied: Bool {
        guard case let .osStatus(code) = self else { return false }
        return code == errSecUserCanceled || code == errSecAuthFailed || code == errSecInteractionNotAllowed
    }

    public var errorDescription: String? {
        switch self {
        case .encodingFailed:
            "凭据 UTF-8 编解码失败。"
        case let .osStatus(code) where code == errSecUserCanceled || code == errSecAuthFailed:
            "未获得本机钥匙串读取授权：若刚重新编译了本地未签名版 TableRay，请在系统弹窗点击“始终允许”，或在密码框重新输入密码保存以刷新当前构建授权。"
        case let .osStatus(code) where code == errSecInteractionNotAllowed:
            "当前环境无法弹出钥匙串授权，请解锁本机“登录”钥匙串后重试。"
        case let .osStatus(code):
            "本机钥匙串访问失败（OSStatus \(code)）。"
        }
    }
}

/// Abstract credential store allowing deterministic in-memory isolation in unit tests and CI.
public protocol KeychainStoring: Sendable {
    var serviceName: String { get }
    func saveSecret(_ secret: String, forAccount account: String) throws
    func loadSecret(forAccount account: String) throws -> String?
    func deleteSecret(forAccount account: String) throws
}

/// Production Apple Keychain adapter strictly scoped to `ChannelEnvironment.keychainService`.
/// Never reads or enumerates any Keychain entries outside TableRay's own channel service.
/// Keeps a process-local in-memory cache so the same secret is never re-prompted repeatedly during a session.
public final class AppleKeychainStore: KeychainStoring, @unchecked Sendable {
    public let serviceName: String
    private let lock = NSLock()
    private var sessionCache: [String: String] = [:]

    public init(serviceName: String) {
        self.serviceName = serviceName
    }

    public convenience init(channelEnvironment: ChannelEnvironment) {
        self.init(serviceName: channelEnvironment.keychainService)
    }

    public func saveSecret(_ secret: String, forAccount account: String) throws {
        guard let secretData = secret.data(using: .utf8) else {
            throw KeychainStoreError.encodingFailed
        }
        let baseQuery: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: serviceName,
            kSecAttrAccount as String: account,
        ]
        // Replace existing item cleanly via Delete + Add so the new entry's ACL belongs to the current binary
        // instead of prompting on SecItemUpdate against an older unsigned local build.
        _ = SecItemDelete(baseQuery as CFDictionary)

        var addQuery = baseQuery
        addQuery[kSecValueData as String] = secretData
        addQuery[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let addStatus = SecItemAdd(addQuery as CFDictionary, nil)
        guard addStatus == errSecSuccess else {
            throw KeychainStoreError.osStatus(addStatus)
        }
        lock.withLock {
            sessionCache[account] = secret
        }
    }

    public func loadSecret(forAccount account: String) throws -> String? {
        if let cached = lock.withLock({ sessionCache[account] }) {
            return cached
        }
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: serviceName,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var result: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound {
            return nil
        }
        guard status == errSecSuccess else {
            throw KeychainStoreError.osStatus(status)
        }
        guard let data = result as? Data, let text = String(data: data, encoding: .utf8) else {
            throw KeychainStoreError.encodingFailed
        }
        lock.withLock {
            sessionCache[account] = text
        }
        return text
    }

    public func deleteSecret(forAccount account: String) throws {
        lock.withLock {
            _ = sessionCache.removeValue(forKey: account)
        }
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: serviceName,
            kSecAttrAccount as String: account,
        ]
        let status = SecItemDelete(query as CFDictionary)
        if status != errSecSuccess, status != errSecItemNotFound {
            throw KeychainStoreError.osStatus(status)
        }
    }
}

/// Deterministic in-memory Keychain substitute for `swift test` and headless CI.
public final class InMemoryKeychainStore: KeychainStoring, @unchecked Sendable {
    public let serviceName: String
    private let lock = NSLock()
    private var entries: [String: String] = [:]

    public init(serviceName: String = "app.tableray.TableRay.test.credentials") {
        self.serviceName = serviceName
    }

    public func saveSecret(_ secret: String, forAccount account: String) throws {
        lock.lock()
        defer { lock.unlock() }
        entries[account] = secret
    }

    public func loadSecret(forAccount account: String) throws -> String? {
        lock.lock()
        defer { lock.unlock() }
        return entries[account]
    }

    public func deleteSecret(forAccount account: String) throws {
        lock.lock()
        defer { lock.unlock() }
        entries.removeValue(forKey: account)
    }
}
