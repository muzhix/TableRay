import Foundation
@preconcurrency import TableRayBridge

/// M3 UniFFI DTO converters isolated under `Services/EngineClient*`.
enum EngineM3BridgeMapper {
    static func fromFfiTableEditCapability(_ cap: FfiTableEditCapability) -> AppTableEditCapability {
        AppTableEditCapability(
            target: EngineM2BridgeMapper.fromFfiObjectIdentity(cap.target),
            schemaDigest: cap.schemaDigest,
            editable: cap.editable,
            readOnlyReason: cap.readOnlyReason,
            primaryKeyColumns: cap.primaryKeyColumns,
            columns: cap.columns.map(fromFfiColumnEditInfo)
        )
    }

    static func fromFfiColumnEditInfo(_ info: FfiColumnEditInfo) -> AppColumnEditInfo {
        let mode: AppColumnEditMode = switch info.editMode {
        case .editable: .editable
        case let .nullOnlyWhenNullable(reason): .nullOnlyWhenNullable(reason: reason)
        case let .readOnly(reason): .readOnly(reason: reason)
        }
        return AppColumnEditInfo(
            meta: AppColumnMeta(
                ordinal: info.meta.ordinal,
                name: info.meta.name,
                dialectType: info.meta.dialectType,
                nullable: info.meta.nullable
            ),
            isPrimaryKey: info.isPrimaryKey,
            isGenerated: info.isGenerated,
            isAutoIncrementOrIdentity: info.isAutoIncrementOrIdentity,
            hasDefault: info.hasDefault,
            editMode: mode
        )
    }

    static func toFfiSubmission(_ sub: AppEditDraftSubmission) -> FfiEditDraftSubmission {
        FfiEditDraftSubmission(
            target: EngineM2BridgeMapper.toFfiObjectIdentity(sub.target),
            baseSchemaDigest: sub.baseSchemaDigest,
            inserts: sub.inserts.map {
                FfiRowInsertDraft(
                    clientRowKey: $0.clientRowKey,
                    cells: $0.cells.map(toFfiNamed)
                )
            },
            updates: sub.updates.map {
                FfiRowUpdateDraft(
                    rowIdentity: EngineBridgeMapper.toFfiRowIdentity($0.rowIdentity),
                    loadedOriginalCells: $0.loadedOriginalCells.map(toFfiNamed),
                    changedCells: $0.changedCells.map(toFfiNamed)
                )
            },
            deletes: sub.deletes.map {
                FfiRowDeleteDraft(
                    rowIdentity: EngineBridgeMapper.toFfiRowIdentity($0.rowIdentity),
                    loadedOriginalCells: $0.loadedOriginalCells.map(toFfiNamed)
                )
            }
        )
    }

    static func fromFfiRowChangePlan(_ plan: FfiRowChangePlan) -> AppRowChangePlan {
        AppRowChangePlan(
            planId: plan.planId,
            target: EngineM2BridgeMapper.fromFfiObjectIdentity(plan.target),
            baseSchemaDigest: plan.baseSchemaDigest,
            steps: plan.steps.map(fromFfiStep),
            insertCount: plan.insertCount,
            updateCount: plan.updateCount,
            deleteCount: plan.deleteCount,
            changedCellCount: plan.changedCellCount,
            previewSql: plan.previewSql,
            requiresProtectedConfirmation: plan.requiresProtectedConfirmation,
            protectedTargetLabel: plan.protectedTargetLabel,
            unacknowledgedDbVerifications: plan.unacknowledgedDbVerifications,
            createdAt: plan.createdAt
        )
    }

    static func toFfiApproval(_ approval: AppWriteApproval) -> FfiWriteApproval {
        FfiWriteApproval(
            expectedConfigRevision: approval.expectedConfigRevision,
            protectedConfirmationText: approval.protectedConfirmationText,
            acknowledgedDbVerifications: approval.acknowledgedDbVerifications,
            riskConfirmed: approval.riskConfirmed
        )
    }

    static func fromFfiRowApplyOutcome(_ outcome: FfiRowApplyOutcome) -> AppRowApplyOutcome {
        switch outcome {
        case let .committed(taskId, receiptId, inserted, updated, deleted):
            .committed(
                taskId: taskId,
                receiptId: receiptId,
                inserted: inserted,
                updated: updated,
                deleted: deleted
            )
        case let .committedReadbackFailed(taskId, receiptId, inserted, updated, deleted, detail):
            .committedReadbackFailed(
                taskId: taskId,
                receiptId: receiptId,
                inserted: inserted,
                updated: updated,
                deleted: deleted,
                readbackErrorDetail: detail
            )
        case let .conflict(taskId, receiptId, conflicts):
            .conflict(
                taskId: taskId,
                receiptId: receiptId,
                conflicts: conflicts.enumerated().map { idx, item in
                    fromFfiConflict(item, index: idx)
                }
            )
        case let .pendingVerification(taskId, receiptId, verificationId, errorDetail):
            .pendingVerification(
                taskId: taskId,
                receiptId: receiptId,
                verificationId: verificationId,
                errorDetail: errorDetail
            )
        }
    }

    static func fromFfiTaskJob(_ job: FfiTaskJobRecord) -> AppTaskJobRecord {
        let kind: AppTaskKind = switch job.taskKind {
        case .rowApply: .rowApply
        case .ddlApply: .ddlApply
        case .export: .export
        case .import: .importData
        case .scriptRun: .scriptRun
        }
        let status: AppTaskStatus = switch job.status {
        case .running: .running
        case .succeeded: .succeeded
        case .failed: .failed
        case .cancelled: .cancelled
        case .pendingVerification: .pendingVerification
        }
        return AppTaskJobRecord(
            taskId: job.taskId,
            taskKind: kind,
            connectionId: job.connectionId,
            planId: job.planId,
            scopeSummary: job.scopeSummary,
            status: status,
            progress: AppTaskProgress(
                rowsProcessed: job.progress.rowsProcessed,
                totalRowsEstimate: job.progress.totalRowsEstimate,
                bytesWritten: job.progress.bytesWritten,
                elapsedMs: job.progress.elapsedMs,
                phaseLabel: job.progress.phaseLabel
            ),
            startedAt: job.startedAt,
            finishedAt: job.finishedAt
        )
    }

    static func fromFfiReceipt(_ rec: FfiExecutionReceiptRecord) -> AppExecutionReceiptRecord {
        AppExecutionReceiptRecord(
            receiptId: rec.receiptId,
            taskId: rec.taskId,
            stepIndex: rec.stepIndex,
            phase: rec.phase,
            affectedSummary: rec.affectedSummary,
            errorCategory: rec.errorCategory.map { "\($0)" },
            serverCode: rec.serverCode,
            sqlstate: rec.sqlstate,
            safeToRetry: rec.safeToRetry,
            verificationGuide: rec.verificationGuide,
            recordedAt: rec.recordedAt
        )
    }

    static func fromFfiProbeResult(_ res: FfiVerificationProbeResult) -> AppVerificationProbeResult {
        let verdict: AppVerificationProbeVerdict = switch res.verdict {
        case .allMatchedCommitted: .allMatchedCommitted
        case .stillAtOriginal: .stillAtOriginal
        case .mixedOrNeedsManualCheck: .mixedOrNeedsManualCheck
        }
        return AppVerificationProbeResult(
            verificationId: res.verificationId,
            verdict: verdict,
            summary: res.summary,
            rowDetails: res.rowDetails.enumerated().map { idx, detail in
                fromFfiProbeDetail(detail, index: idx)
            }
        )
    }

    static func toFfiExportFormat(_ fmt: AppExportFormat) -> FfiExportFormat {
        switch fmt {
        case let .csv(mode, nullSentinel, includeHeader, delimiter):
            let ffiMode: FfiCsvExportMode = mode == .rfc4180Lossless ? .rfc4180Lossless : .spreadsheetSafe
            let ffiNull: FfiCsvNullSentinel = switch nullSentinel {
            case .emptyUnquoted: .emptyUnquoted
            case let .custom(token): .custom(token: token)
            }
            return .csv(
                mode: ffiMode,
                nullSentinel: ffiNull,
                includeHeader: includeHeader,
                delimiter: delimiter
            )
        case let .json(style, preserveBig):
            let ffiStyle: FfiJsonExportStyle = style == .jsonArray ? .jsonArray : .ndjson
            return .json(style: ffiStyle, preserveBigNumbersAsString: preserveBig)
        }
    }

    static func toFfiExportSpec(_ spec: AppExportSpec) -> FfiExportSpec {
        let ffiScope: FfiExportScope = switch spec.scope {
        case let .selection(columns, rows, locators):
            .selection(
                columns: columns.map(toFfiColumnMeta),
                rows: rows.map(toFfiRow),
                unloadedLocators: locators.map {
                    FfiUnloadedCellLocator(
                        rowIndex: $0.rowIndex,
                        columnOrdinal: $0.columnOrdinal,
                        columnName: $0.columnName,
                        rowIdentity: EngineBridgeMapper.toFfiRowIdentity($0.rowIdentity)
                    )
                }
            )
        case let .loadedBuffer(columns, rows, isTruncated):
            .loadedBuffer(
                columns: columns.map(toFfiColumnMeta),
                rows: rows.map(toFfiRow),
                isTruncated: isTruncated
            )
        case let .fullTableBrowse(connId, rev, browseSpec):
            .fullTableBrowse(
                connectionId: connId,
                configRevision: rev,
                browseSpec: EngineM2BridgeMapper.toFfiBrowseSpec(browseSpec)
            )
        case let .fullConfirmedQuery(connId, rev, database, schema, sql):
            .fullConfirmedQuery(
                connectionId: connId,
                configRevision: rev,
                database: database,
                schema: schema,
                confirmedSql: sql
            )
        }
        return FfiExportSpec(
            scope: ffiScope,
            format: toFfiExportFormat(spec.format),
            targetLabel: spec.targetLabel
        )
    }
}

private extension EngineM3BridgeMapper {
    static func toFfiNamed(_ value: AppNamedTypedValue) -> FfiNamedTypedValue {
        FfiNamedTypedValue(
            columnName: value.columnName,
            value: EngineBridgeMapper.toFfiTypedValue(value.value)
        )
    }

    static func fromFfiNamed(_ value: FfiNamedTypedValue) -> AppNamedTypedValue {
        AppNamedTypedValue(
            columnName: value.columnName,
            value: EngineBridgeMapper.fromFfiTypedValue(value.value)
        )
    }

    static func fromFfiRowIdentity(_ rowId: FfiRowIdentity) -> AppRowIdentity {
        AppRowIdentity(
            target: EngineM2BridgeMapper.fromFfiObjectIdentity(rowId.target),
            pkValues: rowId.pkValues.map(fromFfiNamed)
        )
    }

    static func fromFfiStep(_ step: FfiRowPlanStep) -> AppRowPlanStep {
        switch step {
        case let .insert(draft):
            .insert(AppRowInsertDraft(
                clientRowKey: draft.clientRowKey,
                cells: draft.cells.map(fromFfiNamed)
            ))
        case let .update(draft):
            .update(AppRowUpdateDraft(
                rowIdentity: fromFfiRowIdentity(draft.rowIdentity),
                loadedOriginalCells: draft.loadedOriginalCells.map(fromFfiNamed),
                changedCells: draft.changedCells.map(fromFfiNamed)
            ))
        case let .delete(draft):
            .delete(AppRowDeleteDraft(
                rowIdentity: fromFfiRowIdentity(draft.rowIdentity),
                loadedOriginalCells: draft.loadedOriginalCells.map(fromFfiNamed)
            ))
        }
    }

    static func fromFfiConflict(_ rec: FfiConflictRecord, index: Int) -> AppConflictRecord {
        AppConflictRecord(
            id: "conflict_\(index)_\(rec.columnName)",
            rowIdentity: fromFfiRowIdentity(rec.rowIdentity),
            columnName: rec.columnName,
            kind: rec.kind == .rowAlreadyDeleted ? .rowAlreadyDeleted : .valueChanged,
            originalValue: EngineBridgeMapper.fromFfiTypedValue(rec.originalValue),
            currentValue: EngineBridgeMapper.fromFfiTypedValue(rec.currentValue),
            intendedValue: rec.intendedValue.map(EngineBridgeMapper.fromFfiTypedValue)
        )
    }

    static func fromFfiProbeDetail(
        _ detail: FfiVerificationRowProbeDetail,
        index: Int
    ) -> AppVerificationRowProbeDetail {
        let rowOp: AppVerificationExpectedRowOp = switch detail.op {
        case .insert: .insert
        case .update: .update
        case .delete: .delete
        }
        let status: AppVerificationRowProbeStatus = switch detail.status {
        case .matchedIntended: .matchedIntended
        case .matchedOriginal: .matchedOriginal
        case .diverged: .diverged
        case .needsManualCheck: .needsManualCheck
        }
        return AppVerificationRowProbeDetail(
            id: "probe_\(index)",
            rowOp: rowOp,
            rowIdentity: detail.rowIdentity.map(fromFfiRowIdentity),
            status: status,
            expectedCells: detail.expectedCells.map(fromFfiNamed),
            actualCells: detail.actualCells.map(fromFfiNamed),
            note: detail.note
        )
    }

    static func toFfiColumnMeta(_ column: AppColumnMeta) -> FfiColumnMeta {
        FfiColumnMeta(
            ordinal: column.ordinal,
            name: column.name,
            dialectType: column.dialectType,
            nullable: column.nullable
        )
    }

    static func toFfiRow(_ row: AppTypedRow) -> FfiTypedRow {
        FfiTypedRow(values: row.values.map(EngineBridgeMapper.toFfiTypedValue))
    }
}
