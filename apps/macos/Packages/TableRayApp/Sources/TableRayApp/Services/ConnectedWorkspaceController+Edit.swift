import AppKit
import Foundation

/// Active cell editing modal payload.
public struct ActiveCellEditTarget: Identifiable, Sendable, Equatable {
    public let id = UUID()
    public let tabId: String
    public let rowIndex: Int?
    public let insertedRowKey: String?
    public let columnInfo: AppColumnEditInfo
    public let initialValue: AppTypedValue
}

/// Active conflict review modal payload.
public struct ActiveConflictPresentation: Identifiable, Sendable, Equatable {
    public let id = UUID()
    public let tabId: String
    public let tableName: String
    public let conflicts: [AppConflictRecord]
}

/// M3 controlled editing actions on `ConnectedWorkspaceController`.
public extension ConnectedWorkspaceController {
    func probeTableEditCapability(tabId: String) async {
        guard let metaId = metadataSessionId ?? browseSessionId,
              let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item
        else { return }

        if let cap = try? await engine.describeTableEditCapability(
            sessionId: metaId,
            target: state.target
        ) {
            tabRegistry.updateTableTab(id: tabId) { $0.editCapability = cap }
        }
    }

    func openCellEditor(tabId: String, rowIndex: Int, columnOrdinal: Int) async {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let capability = state.editCapability,
              capability.editable,
              let colInfo = capability.columns.first(where: { Int($0.meta.ordinal) == columnOrdinal }),
              rowIndex >= 0, rowIndex < state.rows.count
        else { return }

        if case .readOnly = colInfo.editMode {
            statusMessage = "该列为只读列（主键/生成列），不可原位修改。"
            return
        }

        // Load full value before editing an `Unloaded` cell (never edit truncated preview!).
        let baseValue: AppTypedValue
        let rawVal = columnOrdinal < state.rows[rowIndex].values.count
            ? state.rows[rowIndex].values[columnOrdinal]
            : .null
        if rawVal.isUnloaded {
            baseValue = await fetchFullCellValue(tabId: tabId, rowIndex: rowIndex, column: colInfo.meta)
                ?? rawVal
            if baseValue.isUnloaded {
                statusMessage = "无法拉取超长单元格完整值，已阻止编辑截断预览。"
                return
            }
        } else {
            baseValue = rawVal
        }

        let current = state.editDraft.effectiveValue(
            rowIndex: rowIndex,
            columnOrdinal: columnOrdinal,
            baseline: baseValue
        )
        activeCellEdit = ActiveCellEditTarget(
            tabId: tabId,
            rowIndex: rowIndex,
            insertedRowKey: nil,
            columnInfo: colInfo,
            initialValue: current
        )
    }

    func applyCellDraftEdit(_ target: ActiveCellEditTarget, newValue: AppTypedValue) {
        tabRegistry.updateTableTab(id: target.tabId) { state in
            if let insKey = target.insertedRowKey {
                state.editDraft.updateInsertedCell(
                    clientRowKey: insKey,
                    columnOrdinal: target.columnInfo.meta.ordinal,
                    value: newValue
                )
            } else if let rowIdx = target.rowIndex, rowIdx < state.rows.count {
                let colOrd = Int(target.columnInfo.meta.ordinal)
                let cacheKey = "\(rowIdx):\(colOrd)"
                let baseline = state.loadedFullValues[cacheKey]
                    ?? (colOrd < state.rows[rowIdx].values.count ? state.rows[rowIdx].values[colOrd] : .null)
                state.editDraft.setCellValue(
                    rowIndex: rowIdx,
                    columnOrdinal: colOrd,
                    newValue: newValue,
                    baseline: baseline
                )
            }
        }
        activeCellEdit = nil
    }

    func setCellQuickSentinel(tabId: String, rowIndex: Int, columnOrdinal: Int, value: AppTypedValue) {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let capability = state.editCapability,
              capability.editable,
              let colInfo = capability.columns.first(where: { Int($0.meta.ordinal) == columnOrdinal }),
              rowIndex >= 0, rowIndex < state.rows.count
        else { return }
        if value == .null, !colInfo.meta.nullable || !colInfo.editMode.allowsSettingNull {
            statusMessage = "列 \(colInfo.meta.name) 不允许设为 NULL。"
            return
        }
        if value == .emptyString, !colInfo.editMode.allowsInlineTextEdit {
            statusMessage = "列 \(colInfo.meta.name) 不可原位设为文本空串。"
            return
        }
        let cacheKey = "\(rowIndex):\(columnOrdinal)"
        let baseline = state.loadedFullValues[cacheKey]
            ?? (columnOrdinal < state.rows[rowIndex].values.count ? state.rows[rowIndex].values[columnOrdinal] : .null)
        tabRegistry.updateTableTab(id: tabId) {
            $0.editDraft.setCellValue(
                rowIndex: rowIndex,
                columnOrdinal: columnOrdinal,
                newValue: value,
                baseline: baseline
            )
        }
    }

    func handlePasteIntoTable(tabId: String, tsvText: String) {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let capability = state.editCapability,
              capability.editable,
              let anchorRow = state.selectedRowIndex
        else { return }

        let visibleColumns = state.columns.filter { !state.hiddenColumns.contains($0.name) }
        let anchorVisCol = visibleColumns.firstIndex { Int($0.ordinal) == state.selectedColumnIndex } ?? 0
        let analysis = TablePasteAnalyzer.analyze(
            tsvText: tsvText,
            context: PasteGridContext(
                anchorRow: anchorRow,
                anchorVisibleCol: anchorVisCol,
                visibleColumns: visibleColumns,
                rowCount: state.rows.count,
                editCapability: capability
            )
        )
        if analysis.requiresPreviewConfirmation {
            pendingPastePreview = (tabId, analysis)
        } else {
            applyPasteAnalysis(tabId: tabId, analysis: analysis)
        }
    }

    func applyPasteAnalysis(tabId: String, analysis: PastePreviewAnalysis) {
        tabRegistry.updateTableTab(id: tabId) { state in
            for planned in analysis.plannedCells {
                guard planned.rowIndex < state.rows.count else { continue }
                let cacheKey = "\(planned.rowIndex):\(planned.columnOrdinal)"
                let baseline = state.loadedFullValues[cacheKey]
                    ?? (planned.columnOrdinal < state.rows[planned.rowIndex].values.count
                        ? state.rows[planned.rowIndex].values[planned.columnOrdinal]
                        : .null)
                state.editDraft.setCellValue(
                    rowIndex: planned.rowIndex,
                    columnOrdinal: planned.columnOrdinal,
                    newValue: planned.value,
                    baseline: baseline
                )
            }
        }
        pendingPastePreview = nil
    }

    func prepareEditReview(tabId: String) async {
        guard let metaId = metadataSessionId ?? browseSessionId,
              let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let capability = state.editCapability,
              state.editDraft.hasChanges
        else { return }

        let submission = state.editDraft.buildSubmission(
            target: state.target,
            capability: capability,
            columns: state.columns,
            rows: state.rows,
            loadedFullValues: state.loadedFullValues
        )

        do {
            let plan = try await engine.prepareRowChanges(sessionId: metaId, submission: submission)
            activeReviewError = nil
            activeReviewPlan = (tabId, plan)
        } catch {
            statusMessage = error.localizedDescription
        }
    }

    func commitPreparedPlan(tabId: String, plan: AppRowChangePlan, approval: AppWriteApproval) async {
        isApplyingRowPlan = true
        activeReviewError = nil
        defer { isApplyingRowPlan = false }

        do {
            let outcome = try await engine.applyRowChanges(
                planId: plan.planId,
                approval: approval,
                password: password
            )
            refreshTasksAndAttention()

            switch outcome {
            case let .committed(_, _, inserted, updated, deleted):
                activeReviewPlan = nil
                tabRegistry.updateTableTab(id: tabId) {
                    $0.editDraft.clearAll()
                    $0.committedReadbackFailureDetail = nil
                }
                statusMessage = "已提交到「\(profile.environmentTag.name)」：新增 \(inserted) · 修改 \(updated) · 删除 \(deleted)"
                await reloadTableTab(id: tabId)

            case let .committedReadbackFailed(_, _, inserted, updated, deleted, detail):
                activeReviewPlan = nil
                tabRegistry.updateTableTab(id: tabId) {
                    $0.editDraft.clearAll()
                    $0.committedReadbackFailureDetail =
                        "已提交（新增 \(inserted) · 修改 \(updated) · 删除 \(deleted)），暂时无法刷新当前视图：\(detail)"
                }

            case let .conflict(_, _, conflicts):
                activeReviewPlan = nil
                markConflictsOnDraft(tabId: tabId, conflicts: conflicts)
                activeConflictPresentation = ActiveConflictPresentation(
                    tabId: tabId,
                    tableName: plan.target.objectName,
                    conflicts: conflicts
                )

            case let .pendingVerification(_, _, verificationId, errorDetail):
                activeReviewPlan = nil
                tabRegistry.updateTableTab(id: tabId) { $0.editDraft.clearAll() }
                statusMessage = "连接已断开，提交结果待核实（已锁定本表写入）：\(errorDetail)"
                refreshVerificationsAndMenuBar()
                if let verif = openVerifications.first(where: { $0.verificationId == verificationId }) {
                    activeProbeVerification = verif
                    activeProbeResult = nil
                    activeProbeError = nil
                }
            }
        } catch {
            activeReviewError = error.localizedDescription
        }
    }

    func markConflictsOnDraft(tabId: String, conflicts: [AppConflictRecord]) {
        tabRegistry.updateTableTab(id: tabId) { state in
            state.editDraft.conflictCells.removeAll()
            state.editDraft.conflictDeletedRows.removeAll()
            for rec in conflicts {
                guard let rowIdx = findRowIndex(matching: rec.rowIdentity, in: state) else { continue }
                if rec.kind == .rowAlreadyDeleted {
                    state.editDraft.conflictDeletedRows.insert(rowIdx)
                } else if let col = state.columns.first(where: { $0.name == rec.columnName }) {
                    state.editDraft.conflictCells.insert(
                        CellDraftKey(rowIndex: rowIdx, columnOrdinal: Int(col.ordinal))
                    )
                }
            }
        }
    }

    func findRowIndex(matching rowIdentity: AppRowIdentity, in state: TableTabDocumentState) -> Int? {
        state.rows.indices.first { idx in
            let row = state.rows[idx]
            return rowIdentity.pkValues.allSatisfy { pkVal in
                guard let col = state.columns.first(where: { $0.name == pkVal.columnName }),
                      Int(col.ordinal) < row.values.count
                else { return false }
                return row.values[Int(col.ordinal)] == pkVal.value
            }
        }
    }
}
