import Foundation

/// Review preparation, short-transaction row-plan commit, and conflict marking on `ConnectedWorkspaceController`.
public extension ConnectedWorkspaceController {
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
                statusMessage =
                    "已提交到「\(profile.environmentTag.name)」：新增 \(inserted) · 修改 \(updated) · 删除 \(deleted)"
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
