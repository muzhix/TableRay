import Foundation
@preconcurrency import TableRayBridge

/// M4 `EngineClient` extensions: CreateTable, CSV precheck & fail-fast import, and ScriptRun.
public extension EngineClient {
    func previewCreateTablePlan(
        draft: AppCreateTableDraft
    ) throws -> AppSingleTableDdlPlan {
        do {
            let ffiDraft = EngineM4BridgeMapper.toFfiCreateTableDraft(draft)
            let plan = try handle.previewCreateTablePlan(draft: ffiDraft)
            return EngineSchemaBridgeMapper.fromFfiDdlPlan(plan)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func prepareCreateTablePlan(
        draft: AppCreateTableDraft
    ) throws -> AppSingleTableDdlPlan {
        do {
            let ffiDraft = EngineM4BridgeMapper.toFfiCreateTableDraft(draft)
            let plan = try handle.prepareCreateTablePlan(draft: ffiDraft)
            return EngineSchemaBridgeMapper.fromFfiDdlPlan(plan)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func previewCsvImport(
        sessionId: UInt64,
        spec: AppImportSpec
    ) async throws -> AppImportPrecheckReport {
        do {
            let ffiSpec = EngineM4BridgeMapper.toFfiImportSpec(spec)
            let report = try await handle.previewCsvImport(sessionId: sessionId, spec: ffiSpec)
            return EngineM4BridgeMapper.fromFfiPrecheckReport(report)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func startCsvImport(
        spec: AppImportSpec,
        approval: AppWriteApproval,
        passwordOrToken: String,
        sshPassword: String? = nil
    ) async throws -> AppImportOutcome {
        do {
            let ffiSpec = EngineM4BridgeMapper.toFfiImportSpec(spec)
            let ffiApproval = FfiWriteApproval(
                expectedConfigRevision: approval.expectedConfigRevision,
                protectedConfirmationText: approval.protectedConfirmationText,
                acknowledgedDbVerifications: approval.acknowledgedDbVerifications,
                riskConfirmed: approval.riskConfirmed
            )
            let out = try await handle.startCsvImport(
                spec: ffiSpec,
                approval: ffiApproval,
                passwordOrToken: passwordOrToken,
                sshPassword: sshPassword
            )
            return EngineM4BridgeMapper.fromFfiImportOutcome(out)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func exportImportRemainingCsv(
        taskId: String,
        outputPath: String
    ) throws -> AppRemainingCsvExportOutcome {
        do {
            let out = try handle.exportImportRemainingCsv(taskId: taskId, outputPath: outputPath)
            return EngineM4BridgeMapper.fromFfiRemainingExport(out)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func executeScriptRun(
        sessionId: UInt64,
        connectionId: String,
        engineKind: AppEngineKind,
        fullSql: String,
        rowCap: UInt64? = 10000
    ) async throws -> AppScriptRunReport {
        do {
            let report = try await handle.executeScriptRun(
                sessionId: sessionId,
                connectionId: connectionId,
                engineKind: EngineBridgeMapper.toFfiEngineKind(engineKind),
                fullSql: fullSql,
                rowCap: rowCap
            )
            return EngineM4BridgeMapper.fromFfiScriptReport(report)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }
}
