import Foundation
@preconcurrency import TableRayBridge

/// Schema snapshot, index inspection, and controlled single-table DDL APIs on `EngineClient`.
public extension EngineClient {
    func captureTableSchema(
        sessionId: UInt64,
        target: AppObjectIdentity
    ) async throws -> AppTableSchemaSnapshot {
        do {
            let snap = try await handle.captureTableSchema(
                sessionId: sessionId,
                target: EngineM2BridgeMapper.toFfiObjectIdentity(target)
            )
            return EngineSchemaBridgeMapper.fromFfiSnapshot(snap)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func previewSingleTableDdlPlan(
        snapshot: AppTableSchemaSnapshot,
        draft: TableSchemaDraftState
    ) throws -> AppSingleTableDdlPlan {
        do {
            let ffiDraft = EngineSchemaBridgeMapper.toFfiDraft(snapshot: snapshot, draft: draft)
            let plan = try handle.previewSingleTableDdlPlan(draft: ffiDraft)
            return EngineSchemaBridgeMapper.fromFfiDdlPlan(plan)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func prepareSingleTableDdlPlan(
        snapshot: AppTableSchemaSnapshot,
        draft: TableSchemaDraftState
    ) throws -> AppSingleTableDdlPlan {
        do {
            let ffiDraft = EngineSchemaBridgeMapper.toFfiDraft(snapshot: snapshot, draft: draft)
            let plan = try handle.prepareSingleTableDdlPlan(draft: ffiDraft)
            return EngineSchemaBridgeMapper.fromFfiDdlPlan(plan)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func applySingleTableDdlPlan(
        planId: String,
        approval: AppWriteApproval,
        password: String,
        sshPassword: String? = nil
    ) async throws -> AppDdlApplyOutcome {
        do {
            let outcome = try await handle.applySingleTableDdlPlan(
                planId: planId,
                approval: EngineM3BridgeMapper.toFfiApproval(approval),
                passwordOrToken: password,
                sshPassword: sshPassword
            )
            return EngineSchemaBridgeMapper.fromFfiDdlApplyOutcome(outcome)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }
}
