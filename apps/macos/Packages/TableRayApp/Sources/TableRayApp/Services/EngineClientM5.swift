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
        sshPassword: String? = nil
    ) async throws -> AppDatabaseSchemaSnapshot {
        do {
            let ffiScope = EngineM5BridgeMapper.toFfiScope(scope)
            let snap = try await handle.captureDatabaseSchemaSnapshot(
                connectionId: connectionId,
                database: database,
                schema: schema,
                scope: ffiScope,
                passwordOrToken: passwordOrToken,
                sshPassword: sshPassword
            )
            return EngineM5BridgeMapper.fromFfiSnapshot(snap)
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
