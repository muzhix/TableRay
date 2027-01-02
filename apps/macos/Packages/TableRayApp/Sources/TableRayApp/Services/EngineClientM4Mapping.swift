import Foundation
@preconcurrency import TableRayBridge

/// M4 UniFFI DTO converters (SSH policy, CreateTable, CSV import, ScriptRun).
enum EngineM4BridgeMapper {
    static func fromFfiSshPolicy(_ policy: FfiSshPolicy) -> AppSshPolicy {
        switch policy {
        case .none:
            .none
        case let .openSsh(host, port, user, identityFile, credentialRef):
            .openSsh(
                bastionHost: host,
                bastionPort: port,
                bastionUser: user,
                identityFile: identityFile,
                credentialRef: credentialRef
            )
        }
    }

    static func toFfiSshPolicy(_ policy: AppSshPolicy) -> FfiSshPolicy {
        switch policy {
        case .none:
            .none
        case let .openSsh(host, port, user, identityFile, credentialRef):
            .openSsh(
                bastionHost: host,
                bastionPort: port,
                bastionUser: user,
                identityFile: identityFile,
                credentialRef: credentialRef
            )
        }
    }

    static func toFfiCreateTableDraft(_ draft: AppCreateTableDraft) -> FfiCreateTableDraft {
        FfiCreateTableDraft(
            target: EngineM2BridgeMapper.toFfiObjectIdentity(draft.target),
            engineKind: EngineBridgeMapper.toFfiEngineKind(draft.engineKind),
            comment: draft.comment,
            engine: draft.engine,
            charset: draft.charset,
            collation: draft.collation,
            columns: draft.columns.map { col in
                FfiDraftCreateColumn(
                    name: col.name,
                    dataType: col.dataType,
                    nullable: col.nullable,
                    isPrimaryKey: col.isPrimaryKey,
                    autoIncrementOrIdentity: col.autoIncrementOrIdentity,
                    defaultValue: toFfiDefaultKind(col.defaultValue),
                    comment: col.comment
                )
            }
        )
    }

    private static func toFfiDefaultKind(_ kind: AppColumnDefaultKind) -> FfiColumnDefaultKind {
        switch kind {
        case .none: .none
        case .null: .null
        case let .literal(val): .literal(value: val)
        case let .expression(val): .expression(value: val)
        }
    }

    static func toFfiImportSpec(_ spec: AppImportSpec) -> FfiImportSpec {
        FfiImportSpec(
            target: EngineM2BridgeMapper.toFfiObjectIdentity(spec.target),
            csvPath: spec.csvPath,
            format: FfiCsvFormatOptions(
                delimiter: spec.format.delimiter,
                hasHeader: spec.format.hasHeader,
                nullSentinel: spec.format.nullSentinel,
                unquotedEmptyIsNull: spec.format.unquotedEmptyIsNull,
                trimBom: spec.format.trimBom
            ),
            mappings: spec.mappings.map { mapping in
                FfiImportColumnMapping(
                    csvColumnIndex: mapping.csvColumnIndex,
                    csvHeaderName: mapping.csvHeaderName,
                    targetColumnName: mapping.targetColumnName
                )
            },
            conflictStrategy: spec.conflictStrategy == .insertIgnore ? .insertIgnore : .insertOnly,
            batchSize: spec.batchSize
        )
    }

    static func fromFfiPrecheckReport(_ report: FfiImportPrecheckReport) -> AppImportPrecheckReport {
        AppImportPrecheckReport(
            csvHeaders: report.csvHeaders,
            totalDataRows: report.totalDataRows,
            validRows: report.validRows,
            issueCount: report.issueCount,
            sampleIssues: report.sampleIssues.map { issue in
                AppImportPrecheckIssue(
                    csvLineNumber: issue.csvLineNumber,
                    columnName: issue.columnName,
                    kind: fromFfiIssueKind(issue.kind),
                    message: issue.message
                )
            },
            previewRows: report.previewRows.map { row in
                row.map(EngineBridgeMapper.fromFfiTypedValue)
            },
            canProceed: report.canProceed
        )
    }

    private static func fromFfiIssueKind(_ kind: FfiImportIssueKind) -> AppImportIssueKind {
        switch kind {
        case .columnCountMismatch: .columnCountMismatch
        case .nullInNotNullColumn: .nullInNotNullColumn
        case .typeParseError: .typeParseError
        case .invalidUtf8: .invalidUtf8
        case .targetColumnReadOnly: .targetColumnReadOnly
        case .missingRequiredTargetColumn: .missingRequiredTargetColumn
        }
    }

    static func fromFfiImportOutcome(_ out: FfiImportOutcome) -> AppImportOutcome {
        switch out {
        case let .succeeded(task, receipt, batches, rows):
            .succeeded(
                task: EngineM3BridgeMapper.fromFfiTaskJob(task),
                receipt: EngineM3BridgeMapper.fromFfiReceipt(receipt),
                committedBatches: batches,
                committedRows: rows
            )
        case let .failedPartial(
            task, receipt, batches, rows, failedBatch, startLine, endLine, remaining, resumeIdx, errMsg
        ):
            .failedPartial(
                task: EngineM3BridgeMapper.fromFfiTaskJob(task),
                receipt: EngineM3BridgeMapper.fromFfiReceipt(receipt),
                committedBatches: batches,
                committedRows: rows,
                failedBatchIndex: failedBatch,
                failedCsvStartLine: startLine,
                failedCsvEndLine: endLine,
                remainingUnimportedRows: remaining,
                resumeFromDataRowIndex: resumeIdx,
                errorMessage: errMsg
            )
        case let .cancelled(task, receipt, batches, rows, remaining, resumeIdx):
            .cancelled(
                task: EngineM3BridgeMapper.fromFfiTaskJob(task),
                receipt: EngineM3BridgeMapper.fromFfiReceipt(receipt),
                committedBatches: batches,
                committedRows: rows,
                remainingUnimportedRows: remaining,
                resumeFromDataRowIndex: resumeIdx
            )
        case let .pendingVerification(task, verification, batches, rows, uncertainBatch):
            .pendingVerification(
                task: EngineM3BridgeMapper.fromFfiTaskJob(task),
                verification: EngineM2BridgeMapper.fromFfiVerification(verification),
                committedBatches: batches,
                committedRows: rows,
                uncertainBatchIndex: uncertainBatch
            )
        }
    }

    static func fromFfiRemainingExport(_ out: FfiRemainingCsvExportOutcome) -> AppRemainingCsvExportOutcome {
        AppRemainingCsvExportOutcome(
            outputPath: out.outputPath,
            exportedDataRows: out.exportedDataRows,
            bytesWritten: out.bytesWritten
        )
    }

    static func fromFfiScriptReport(_ report: FfiScriptRunReport) -> AppScriptRunReport {
        AppScriptRunReport(
            taskId: report.taskId,
            totalStatements: report.totalStatements,
            executed: report.executed.map { stmt in
                AppScriptStatementOutcome(
                    index: stmt.index,
                    sqlPreview: stmt.sqlPreview,
                    startLine: stmt.startLine,
                    startCol: stmt.startCol,
                    durationMs: stmt.durationMs,
                    affectedRows: stmt.affectedRows,
                    resultRowCount: stmt.resultRowCount
                )
            },
            failed: report.failed.map { failed in
                AppScriptFailedStatement(
                    index: failed.index,
                    sqlPreview: failed.sqlPreview,
                    startLine: failed.startLine,
                    startCol: failed.startCol,
                    errorMessage: failed.error.localizedDescription
                )
            },
            skipped: report.skipped.map { stmt in
                AppScriptSkippedStatement(
                    index: stmt.index,
                    sqlPreview: stmt.sqlPreview,
                    startLine: stmt.startLine,
                    startCol: stmt.startCol
                )
            },
            cancelled: report.cancelled,
            unknownAfterDisconnect: report.unknownAfterDisconnect,
            verificationId: report.verificationId,
            finalTransactionState: EngineM2BridgeMapper.fromFfiTxState(report.finalTransactionState),
            totalDurationMs: report.totalDurationMs
        )
    }
}
