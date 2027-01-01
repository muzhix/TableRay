import Foundation
@preconcurrency import TableRayBridge

/// M3 extension on `EngineClient` exposing controlled row editing (ADR-0001), verification probe
/// (ADR-0002), streaming atomic export (`T06`), and unified Task Center APIs.
public extension EngineClient {
    func describeTableEditCapability(
        sessionId: UInt64,
        target: AppObjectIdentity
    ) async throws -> AppTableEditCapability {
        do {
            let cap = try await handle.describeTableEditCapability(
                sessionId: sessionId,
                target: EngineM2BridgeMapper.toFfiObjectIdentity(target)
            )
            return EngineM3BridgeMapper.fromFfiTableEditCapability(cap)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func prepareRowChanges(
        sessionId: UInt64,
        submission: AppEditDraftSubmission
    ) async throws -> AppRowChangePlan {
        do {
            let plan = try await handle.prepareRowChanges(
                sessionId: sessionId,
                submission: EngineM3BridgeMapper.toFfiSubmission(submission)
            )
            return EngineM3BridgeMapper.fromFfiRowChangePlan(plan)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func previewRowChanges(
        sessionId: UInt64,
        submission: AppEditDraftSubmission
    ) async throws -> AppRowChangePlan {
        do {
            let plan = try await handle.previewRowChanges(
                sessionId: sessionId,
                submission: EngineM3BridgeMapper.toFfiSubmission(submission)
            )
            return EngineM3BridgeMapper.fromFfiRowChangePlan(plan)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func applyRowChanges(
        planId: String,
        approval: AppWriteApproval,
        password: String,
        sshPassword: String? = nil
    ) async throws -> AppRowApplyOutcome {
        do {
            let out = try await handle.applyRowChanges(
                planId: planId,
                approval: EngineM3BridgeMapper.toFfiApproval(approval),
                password: password,
                sshPassword: sshPassword
            )
            return EngineM3BridgeMapper.fromFfiRowApplyOutcome(out)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func listVerifications(includeResolved: Bool = false) throws -> [AppVerificationItem] {
        do {
            return try handle.listVerifications(includeResolved: includeResolved)
                .map(EngineM2BridgeMapper.fromFfiVerification)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func probeVerification(
        verificationId: String,
        password: String,
        sshPassword: String? = nil
    ) async throws -> AppVerificationProbeResult {
        do {
            let res = try await handle.probeVerification(
                verificationId: verificationId,
                password: password,
                sshPassword: sshPassword
            )
            return EngineM3BridgeMapper.fromFfiProbeResult(res)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func resolveVerificationByReadback(
        verificationId: String,
        note: String
    ) throws -> AppVerificationItem {
        do {
            let item = try handle.resolveVerificationByReadback(
                verificationId: verificationId,
                note: note
            )
            return EngineM2BridgeMapper.fromFfiVerification(item)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func listTaskJobs(limit: UInt32 = 100) throws -> [AppTaskJobRecord] {
        do {
            return try handle.listTaskJobs(limit: limit).map(EngineM3BridgeMapper.fromFfiTaskJob)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func listTaskReceipts(taskId: String) throws -> [AppExecutionReceiptRecord] {
        do {
            return try handle.listTaskReceipts(taskId: taskId)
                .map(EngineM3BridgeMapper.fromFfiReceipt)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    @discardableResult
    func cancelTask(taskId: String) -> Bool {
        handle.cancelTask(taskId: taskId)
    }

    func attentionSummary() throws -> AppAttentionSummary {
        do {
            let out = try handle.attentionSummary()
            return AppAttentionSummary(
                openVerificationCount: out.openVerificationCount,
                failedAttentionCount: out.failedAttentionCount,
                runningTaskCount: out.runningTaskCount
            )
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func previewExportSample(format: AppExportFormat) -> AppExportPreviewSample {
        let out = handle.previewExportSample(format: EngineExportBridgeMapper.toFfiExportFormat(format))
        return AppExportPreviewSample(previewText: out.previewText, warnings: out.warnings)
    }

    func formatRowsCopyAs(request: AppCopyAsRequest) throws -> String {
        do {
            return try handle.formatRowsCopyAs(req: EngineExportBridgeMapper.toFfiCopyAsRequest(request))
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func startExport(
        spec: AppExportSpec,
        targetPath: String,
        password: String?,
        sshPassword: String? = nil
    ) async throws -> AppExportOutcome {
        do {
            let out = try await handle.startExport(
                spec: EngineExportBridgeMapper.toFfiExportSpec(spec),
                targetPath: targetPath,
                password: password,
                sshPassword: sshPassword
            )
            return AppExportOutcome(
                taskId: out.taskId,
                rowsWritten: out.rowsWritten,
                bytesWritten: out.bytesWritten,
                outputPath: out.outputPath,
                cancelled: out.cancelled,
                uncoveredSummary: out.uncoveredSummary
            )
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }
}
