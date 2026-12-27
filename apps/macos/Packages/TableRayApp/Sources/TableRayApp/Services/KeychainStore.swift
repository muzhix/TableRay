import Foundation
import Security

/// Error raised when accessing TableRay's channel-isolated Keychain service.
public enum KeychainStoreError: Error, Sendable, Equatable {
    case encodingFailed
    case osStatus(Int32)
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
public final class AppleKeychainStore: KeychainStoring, Sendable {
    public let serviceName: String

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
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: serviceName,
            kSecAttrAccount as String: account,
        ]
        let attributes: [String: Any] = [
            kSecValueData as String: secretData,
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
        ]

        let updateStatus = SecItemUpdate(query as CFDictionary, attributes as CFDictionary)
        if updateStatus == errSecSuccess {
            return
        }
        if updateStatus == errSecItemNotFound {
            var addQuery = query
            addQuery[kSecValueData as String] = secretData
            addQuery[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
            let addStatus = SecItemAdd(addQuery as CFDictionary, nil)
            if addStatus != errSecSuccess {
                throw KeychainStoreError.osStatus(addStatus)
            }
            return
        }
        throw KeychainStoreError.osStatus(updateStatus)
    }

    public func loadSecret(forAccount account: String) throws -> String? {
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
        return text
    }

    public func deleteSecret(forAccount account: String) throws {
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
