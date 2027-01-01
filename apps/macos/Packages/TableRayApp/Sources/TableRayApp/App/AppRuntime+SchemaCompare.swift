import Foundation

/// Codable, credential-free launch payload for `TableRaySceneID.schemaCompare`.
/// Strictly omits passwords/tokens so macOS window restoration never persists secrets.
public struct SchemaCompareLaunchPayload: Hashable, Codable, Sendable {
    public let launchId: UUID
    public let initialSourceConnectionId: String?
    public let initialDatabase: String?
    public let initialSchema: String?
    public let initialTableName: String?

    public init(
        launchId: UUID = UUID(),
        initialSourceConnectionId: String? = nil,
        initialDatabase: String? = nil,
        initialSchema: String? = nil,
        initialTableName: String? = nil
    ) {
        self.launchId = launchId
        self.initialSourceConnectionId = initialSourceConnectionId
        self.initialDatabase = initialDatabase
        self.initialSchema = initialSchema
        self.initialTableName = initialTableName
    }
}

public extension AppRuntime {
    /// Opens a dedicated cross-environment Schema Compare document window.
    func openSchemaCompare(
        sourceConnectionId: String? = nil,
        database: String? = nil,
        schema: String? = nil,
        tableName: String? = nil
    ) {
        bootstrapEngineIfNeeded()
        let payload = SchemaCompareLaunchPayload(
            initialSourceConnectionId: sourceConnectionId,
            initialDatabase: database,
            initialSchema: schema,
            initialTableName: tableName
        )
        openSchemaCompareHandler?(payload)
    }
}
