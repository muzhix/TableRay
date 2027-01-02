import Foundation

public struct AppDriverDescriptor: Sendable, Equatable, Hashable {
    public let engineKind: AppEngineKind
    public let driverCrate: String
    public let targetServerBaseline: String
    public let defaultPort: UInt16
    public let usesSchemaNamespace: Bool
    public let defaultSchemaName: String?
    public let requiresReconnectOnDatabaseSwitch: Bool

    public init(
        engineKind: AppEngineKind,
        driverCrate: String,
        targetServerBaseline: String,
        defaultPort: UInt16,
        usesSchemaNamespace: Bool,
        defaultSchemaName: String?,
        requiresReconnectOnDatabaseSwitch: Bool
    ) {
        self.engineKind = engineKind
        self.driverCrate = driverCrate
        self.targetServerBaseline = targetServerBaseline
        self.defaultPort = defaultPort
        self.usesSchemaNamespace = usesSchemaNamespace
        self.defaultSchemaName = defaultSchemaName
        self.requiresReconnectOnDatabaseSwitch = requiresReconnectOnDatabaseSwitch
    }

    public static func builtInDefault(for engineKind: AppEngineKind) -> AppDriverDescriptor {
        let entry = AppEngineCatalogEntry.builtInDefault(for: engineKind)
        return AppDriverDescriptor(
            engineKind: engineKind,
            driverCrate: "tableray-\(engineKind.shortLabel.lowercased())",
            targetServerBaseline: entry.targetServerBaseline,
            defaultPort: entry.defaultPort ?? 0,
            usesSchemaNamespace: entry.usesSchemaNamespace,
            defaultSchemaName: entry.defaultSchemaName,
            requiresReconnectOnDatabaseSwitch: entry.requiresReconnectOnDatabaseSwitch
        )
    }
}

public struct AppEngineCatalogEntry: Sendable, Equatable, Hashable, Identifiable {
    public let engineKind: AppEngineKind
    public let displayName: String
    public let shortLabel: String
    public let category: AppEngineCategory
    public let supportedEndpoints: [AppEndpointKind]
    public let defaultEndpoint: AppEndpointKind
    public let defaultPort: UInt16?
    public let usesSchemaNamespace: Bool
    public let defaultSchemaName: String?
    public let requiresReconnectOnDatabaseSwitch: Bool
    public let supportsTimezonePolicy: Bool
    public let isAnalyticalReadOnlyFirst: Bool
    public let targetServerBaseline: String
    public let capabilitySummary: String
    public let searchAliases: [String]
    public let uriSchemes: [String]
    public let isCompiledEnabled: Bool
    public let unavailableHint: String?

    public var id: AppEngineKind { engineKind }

    public var subtitleLine: String {
        switch defaultEndpoint {
        case .tcp:
            if let defaultPort {
                return "TCP · \(String(defaultPort))"
            }
            return "TCP 网络"
        case .localFile:
            return supportedEndpoints.contains(.cloudHttp) ? "本地文件 / HTTP" : "本地文件 · 零部署"
        case .cloudHttp:
            if let defaultPort {
                return "HTTP · \(String(defaultPort))"
            }
            return "云端 HTTP"
        }
    }

    public func matchesSearch(_ query: String) -> Bool {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !trimmed.isEmpty else { return true }
        let hitPrimary = displayName.lowercased().contains(trimmed)
            || shortLabel.lowercased().contains(trimmed)
            || targetServerBaseline.lowercased().contains(trimmed)
            || capabilitySummary.lowercased().contains(trimmed)
        if hitPrimary {
            return true
        }
        return searchAliases.contains { $0.lowercased().contains(trimmed) }
    }
}

public enum AppDriverDescriptorRegistry {
    private static let lock = NSLock()
    private nonisolated(unsafe) static var cached: [AppEngineKind: AppDriverDescriptor] = Dictionary(
        uniqueKeysWithValues: AppEngineKind.allCases.map { ($0, .builtInDefault(for: $0)) }
    )

    public static func update(_ descriptors: [AppDriverDescriptor]) {
        guard !descriptors.isEmpty else { return }
        lock.lock()
        defer { lock.unlock() }
        for desc in descriptors {
            cached[desc.engineKind] = desc
        }
    }

    public static func descriptor(for engineKind: AppEngineKind) -> AppDriverDescriptor {
        lock.lock()
        defer { lock.unlock() }
        return cached[engineKind] ?? .builtInDefault(for: engineKind)
    }

    public static func allDescriptors() -> [AppEngineKind: AppDriverDescriptor] {
        lock.lock()
        defer { lock.unlock() }
        return cached
    }
}

public enum AppEngineCatalogRegistry {
    private static let lock = NSLock()
    private nonisolated(unsafe) static var cached: [AppEngineCatalogEntry] = AppEngineKind.allCases.map {
        .builtInDefault(for: $0)
    }

    public static func update(_ entries: [AppEngineCatalogEntry]) {
        guard !entries.isEmpty else { return }
        lock.lock()
        defer { lock.unlock() }
        cached = entries
    }

    public static func allEntries() -> [AppEngineCatalogEntry] {
        lock.lock()
        defer { lock.unlock() }
        return cached
    }

    public static func entry(for engineKind: AppEngineKind) -> AppEngineCatalogEntry {
        lock.lock()
        defer { lock.unlock() }
        return cached.first { $0.engineKind == engineKind } ?? .builtInDefault(for: engineKind)
    }
}
