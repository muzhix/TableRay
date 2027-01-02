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
        switch engineKind {
        case .mysql:
            AppDriverDescriptor(
                engineKind: .mysql,
                driverCrate: "tableray-mysql",
                targetServerBaseline: "MySQL 8.0 / 8.4 (compatible 5.7+ / 9.x)",
                defaultPort: 3306,
                usesSchemaNamespace: false,
                defaultSchemaName: nil,
                requiresReconnectOnDatabaseSwitch: false
            )
        case .postgres:
            AppDriverDescriptor(
                engineKind: .postgres,
                driverCrate: "tableray-postgres",
                targetServerBaseline: "PostgreSQL 14–17 (compatible 12+ / 18+)",
                defaultPort: 5432,
                usesSchemaNamespace: true,
                defaultSchemaName: "public",
                requiresReconnectOnDatabaseSwitch: true
            )
        }
    }
}

public enum AppDriverDescriptorRegistry {
    private static let lock = NSLock()
    private nonisolated(unsafe) static var cached: [AppEngineKind: AppDriverDescriptor] = [
        .mysql: .builtInDefault(for: .mysql),
        .postgres: .builtInDefault(for: .postgres),
    ]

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
