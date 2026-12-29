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
            dialect: EngineBridgeMapper.toFfiDialect(draft.dialect),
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
            mappings: spec.mappings.map { m in
                FfiImportColumnMapping(
                    csvColumnIndex: m.csvColumnIndex,
                    csvHeaderName: m.csvHeaderName,
                    targetColumnName: m.targetColumnName
                )
            },
            conflictStrategy: spec.conflictStrategy == .insertIgnore ? .insertIgnore : .insertOnly,
            batchSize: spec.batchSize
        )
    }

    static func fromFfiPrecheckReport(_ r: FfiImportPrecheckReport) -> AppImportPrecheckReport {
        AppImportPrecheckReport(
            csvHeaders: r.csvHeaders,
            totalDataRows: r.totalDataRows,
            validRows: r.validRows,
            issueCount: r.issueCount,
            sampleIssues: r.sampleIssues.map { issue in
                AppImportPrecheckIssue(
                    csvLineNumber: issue.csvLineNumber,
                    columnName: issue.columnName,
                    kind: fromFfiIssueKind(issue.kind),
                    message: issue.message
                )
            },
            previewRows: r.previewRows.map { row in
                row.map(EngineBridgeMapper.fromFfiTypedValue)
            },
            canProceed: r.canProceed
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
        case let .succeeded(task, receipt, committedBatches, committedRows):
            .succeeded(
                task: EngineM3BridgeMapper.fromFfiTaskJob(task),
                receipt: EngineM3BridgeMapper.fromFfiReceipt(receipt),
                committedBatches: committedBatches,
                committedRows: committedRows
            )
        case let .failedPartial(
            task,
            receipt,
            committedBatches,
            committedRows,
            failedBatchIndex,
            failedCsvStartLine,
            failedCsvEndLine,
            remainingUnimportedRows,
            resumeFromDataRowIndex,
            errorMessage
        ):
            .failedPartial(
                task: EngineM3BridgeMapper.fromFfiTaskJob(task),
                receipt: EngineM3BridgeMapper.fromFfiReceipt(receipt),
                committedBatches: committedBatches,
                committedRows: committedRows,
                failedBatchIndex: failedBatchIndex,
                failedCsvStartLine: failedCsvStartLine,
                failedCsvEndLine: failedCsvEndLine,
                remainingUnimportedRows: remainingUnimportedRows,
                resumeFromDataRowIndex: resumeFromDataRowIndex,
                errorMessage: errorMessage
            )
        case let .cancelled(
            task,
            receipt,
            committedBatches,
            committedRows,
            remainingUnimportedRows,
            resumeFromDataRowIndex
        ):
            .cancelled(
                task: EngineM3BridgeMapper.fromFfiTaskJob(task),
                receipt: EngineM3BridgeMapper.fromFfiReceipt(receipt),
                committedBatches: committedBatches,
                committedRows: committedRows,
                remainingUnimportedRows: remainingUnimportedRows,
                resumeFromDataRowIndex: resumeFromDataRowIndex
            )
        case let .pendingVerification(
            task,
            verification,
            committedBatches,
            committedRows,
            uncertainBatchIndex
        ):
            .pendingVerification(
                task: EngineM3BridgeMapper.fromFfiTaskJob(task),
                verification: EngineM2BridgeMapper.fromFfiVerification(verification),
                committedBatches: committedBatches,
                committedRows: committedRows,
                uncertainBatchIndex: uncertainBatchIndex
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

    static func fromFfiScriptReport(_ r: FfiScriptRunReport) -> AppScriptRunReport {
        AppScriptRunReport(
            taskId: r.taskId,
            totalStatements: r.totalStatements,
            executed: r.executed.map { s in
                AppScriptStatementOutcome(
                    index: s.index,
                    sqlPreview: s.sqlPreview,
                    startLine: s.startLine,
                    startCol: s.startCol,
                    durationMs: s.durationMs,
                    affectedRows: s.affectedRows,
                    resultRowCount: s.resultRowCount
                )
            },
            failed: r.failed.map { f in
                AppScriptFailedStatement(
                    index: f.index,
                    sqlPreview: f.sqlPreview,
                    startLine: f.startLine,
                    startCol: f.startCol,
                    errorMessage: f.error.localizedDescription
                )
            },
            skipped: r.skipped.map { s in
                AppScriptSkippedStatement(
                    index: s.index,
                    sqlPreview: s.sqlPreview,
                    startLine: s.startLine,
                    startCol: s.startCol
                )
            },
            cancelled: r.cancelled,
            unknownAfterDisconnect: r.unknownAfterDisconnect,
            verificationId: r.verificationId,
            finalTransactionState: EngineM2BridgeMapper.fromFfiTxState(r.finalTransactionState),
            totalDurationMs: r.totalDurationMs
        )
    }
}
