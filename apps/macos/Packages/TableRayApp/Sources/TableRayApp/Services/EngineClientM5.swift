import Foundation
@preconcurrency import TableRayBridge

/// M5 `EngineClient` extensions: cross-environment schema snapshot capture,
/// offline snapshot loading, deterministic diff, PlanOnly migration planning, and atomic export.
public extension EngineClient {
    func captureDatabaseSchemaSnapshot(
        connectionId: String,
        database: String,
        schema: String?,
        scope: AppSnapshotScopeKind,
        passwordOrToken: String,
        sshPassword: String? = nil,
        allowLocalStore: Bool = true
    ) async throws -> AppDatabaseSchemaSnapshot {
        do {
            let ffiScope = EngineM5BridgeMapper.toFfiScope(scope)
            let snap = try await handle.captureDatabaseSchemaSnapshot(
                connectionId: connectionId,
                database: database,
                schema: schema,
                scope: ffiScope,
                passwordOrToken: passwordOrToken,
                sshPassword: sshPassword,
                allowLocalStore: allowLocalStore
            )
            return EngineM5BridgeMapper.fromFfiSnapshot(snap)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func listProfileDatabases(
        connectionId: String,
        passwordOrToken: String,
        sshPassword: String? = nil
    ) async throws -> [AppDatabaseEntry] {
        do {
            return try await handle.listProfileDatabases(
                connectionId: connectionId,
                passwordOrToken: passwordOrToken,
                sshPassword: sshPassword
            ).map {
                AppDatabaseEntry(name: $0.name, isSystem: $0.isSystem, accessible: $0.accessible)
            }
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func listProfileSchemas(
        connectionId: String,
        database: String,
        passwordOrToken: String,
        sshPassword: String? = nil
    ) async throws -> [AppSchemaNamespaceEntry] {
        do {
            return try await handle.listProfileSchemas(
                connectionId: connectionId,
                database: database,
                passwordOrToken: passwordOrToken,
                sshPassword: sshPassword
            ).map {
                AppSchemaNamespaceEntry(name: $0.name, isSystem: $0.isSystem, isDefault: $0.isDefault)
            }
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func listProfileTables(
        connectionId: String,
        database: String,
        schema: String?,
        passwordOrToken: String,
        sshPassword: String? = nil
    ) async throws -> [AppObjectSummary] {
        do {
            return try await handle.listProfileTables(
                connectionId: connectionId,
                database: database,
                schema: schema,
                passwordOrToken: passwordOrToken,
                sshPassword: sshPassword
            ).map(EngineM2BridgeMapper.fromFfiObjectSummary)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func previewMigrationPlan(
        desiredSnapshotJson: String,
        targetSnapshotJson: String,
        request: AppMigrationPlanRequest
    ) throws -> AppMigrationPlan {
        do {
            let ffiReq = EngineM5BridgeMapper.toFfiPlanRequest(request)
            let plan = try handle.previewMigrationPlan(
                desiredSnapshotJson: desiredSnapshotJson,
                targetSnapshotJson: targetSnapshotJson,
                request: ffiReq
            )
            return EngineM5BridgeMapper.fromFfiPlan(plan)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func loadSchemaSnapshotFromJson(
        _ snapshotJson: String
    ) throws -> AppDatabaseSchemaSnapshot {
        do {
            let snap = try handle.loadSchemaSnapshotFromJson(snapshotJson: snapshotJson)
            return EngineM5BridgeMapper.fromFfiSnapshot(snap)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func diffSchemaSnapshots(
        desiredSnapshotJson: String,
        targetSnapshotJson: String,
        filterMetadataOnly: Bool = false
    ) throws -> AppSchemaDiff {
        do {
            let diff = try handle.diffSchemaSnapshots(
                desiredSnapshotJson: desiredSnapshotJson,
                targetSnapshotJson: targetSnapshotJson,
                filterMetadataOnly: filterMetadataOnly
            )
            return EngineM5BridgeMapper.fromFfiDiff(diff)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func prepareMigrationPlan(
        desiredSnapshotJson: String,
        targetSnapshotJson: String,
        request: AppMigrationPlanRequest
    ) throws -> AppMigrationPlan {
        do {
            let ffiReq = EngineM5BridgeMapper.toFfiPlanRequest(request)
            let plan = try handle.prepareMigrationPlan(
                desiredSnapshotJson: desiredSnapshotJson,
                targetSnapshotJson: targetSnapshotJson,
                request: ffiReq
            )
            return EngineM5BridgeMapper.fromFfiPlan(plan)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func exportMigrationBundle(
        planJson: String,
        outputPath: String,
        bundleMode: AppMigrationBundleMode
    ) throws -> AppMigrationBundleReceipt {
        do {
            let ffiMode = EngineM5BridgeMapper.toFfiBundleMode(bundleMode)
            let receipt = try handle.exportMigrationBundle(
                planJson: planJson,
                outputPath: outputPath,
                bundleMode: ffiMode
            )
            return EngineM5BridgeMapper.fromFfiBundleReceipt(receipt)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }
}
