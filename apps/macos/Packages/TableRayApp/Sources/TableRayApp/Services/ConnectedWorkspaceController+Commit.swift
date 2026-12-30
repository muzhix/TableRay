import Foundation

/// Explicit reason why a table row submission must pause at the confirmation sheet.
public enum RowCommitConfirmationReason: Equatable, Sendable {
    case protectedProfile
    case objectVerificationBlocked
    case databaseVerificationPending
}

/// Deterministic routing decision for table row submission (`docs/row-commit-transaction-ux-design.md §3.1`).
public enum RowCommitRoute: Equatable, Sendable {
    case directApply
    case requireConfirmation(reason: RowCommitConfirmationReason)
}

/// Pure, unit-testable router deciding whether `✓ 提交` (`⌘↵`) can apply directly in a short
/// transaction (`Standard` + no gates) or must present explicit confirmation (`Protected` / open gates).
public enum RowCommitRouter {
    public static func decideRoute(
        safetyProfile: AppSafetyProfile,
        target: AppObjectIdentity,
        openVerifications: [AppVerificationItem]
    ) -> RowCommitRoute {
        let hasBlockingObject = openVerifications.contains { item in
            if case let .object(blocked) = item.scope {
                return blocked.connectionId == target.connectionId
                    && blocked.database == target.database
                    && blocked.schema == target.schema
                    && blocked.objectName == target.objectName
            }
            return false
        }
        if hasBlockingObject {
            return .requireConfirmation(reason: .objectVerificationBlocked)
        }
        if safetyProfile == .protected {
            return .requireConfirmation(reason: .protectedProfile)
        }
        let hasPendingDatabase = openVerifications.contains { item in
            if case let .database(connId, database) = item.scope {
                return connId == target.connectionId && database == target.database
            }
            return false
        }
        if hasPendingDatabase {
            return .requireConfirmation(reason: .databaseVerificationPending)
        }
        return .directApply
    }
}

/// Review preparation, stateless SQL preview, short-transaction row-plan commit, and conflict marking
/// on `ConnectedWorkspaceController`.
public extension ConnectedWorkspaceController {
    /// Unified table submit entry (`✓ 提交` / `⌘↵`):
    /// - `Standard` without open verification gates: freezes plan and applies directly in a short transaction.
    /// - `Protected` or open `Object`/`Database` verification gates: opens explicit confirmation sheet.
    func submitTableDraft(tabId: String) async {
        guard !isApplyingRowPlan,
              let metaId = metadataSessionId ?? browseSessionId,
              let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let capability = state.editCapability,
              state.editDraft.hasChanges
        else { return }

        let route = RowCommitRouter.decideRoute(
            safetyProfile: profile.safetyProfile,
            target: state.target,
            openVerifications: openVerifications
        )

        let submission = state.editDraft.buildSubmission(
            target: state.target,
            capability: capability,
            columns: state.columns,
            rows: state.rows,
            loadedFullValues: state.loadedFullValues
        )

        if route == .directApply {
            isApplyingRowPlan = true
        }

        do {
            let plan = try await engine.prepareRowChanges(sessionId: metaId, submission: submission)
            activeReviewError = nil

            let canDirectApply = route == .directApply
                && !plan.requiresProtectedConfirmation
                && plan.unacknowledgedDbVerifications.isEmpty

            if canDirectApply {
                let approval = AppWriteApproval(
                    expectedConfigRevision: profile.configRevision,
                    protectedConfirmationText: nil,
                    acknowledgedDbVerifications: []
                )
                await commitPreparedPlan(tabId: tabId, plan: plan, approval: approval)
            } else {
                isApplyingRowPlan = false
                activeReviewPlan = (tabId, plan)
            }
        } catch {
            isApplyingRowPlan = false
            statusMessage = error.localizedDescription
        }
    }

    /// Statelessly refreshes the non-modal SQL preview & diff drawer without persisting `change_plans`.
    func refreshChangePreview(tabId: String) async {
        guard let metaId = metadataSessionId ?? browseSessionId,
              let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item
        else { return }

        guard state.editDraft.hasChanges else {
            clearTabChangePreview(tabId: tabId, closeDrawer: true)
            return
        }
        guard let capability = state.editCapability else { return }
        if let missingMessage = missingRequiredMessage(for: state.editDraft, capability: capability) {
            tabRegistry.updateTableTab(id: tabId) {
                $0.changePreviewPlan = nil
                $0.changePreviewError = missingMessage
                $0.isRefreshingChangePreview = false
            }
            return
        }

        tabRegistry.updateTableTab(id: tabId) {
            $0.isRefreshingChangePreview = true
            $0.changePreviewError = nil
        }

        let submission = state.editDraft.buildSubmission(
            target: state.target,
            capability: capability,
            columns: state.columns,
            rows: state.rows,
            loadedFullValues: state.loadedFullValues
        )

        do {
            let previewPlan = try await engine.previewRowChanges(sessionId: metaId, submission: submission)
            tabRegistry.updateTableTab(id: tabId) {
                $0.changePreviewPlan = previewPlan
                $0.changePreviewError = nil
                $0.isRefreshingChangePreview = false
            }
        } catch {
            tabRegistry.updateTableTab(id: tabId) {
                $0.changePreviewPlan = nil
                $0.changePreviewError = error.localizedDescription
                $0.isRefreshingChangePreview = false
            }
        }
    }

    private func missingRequiredMessage(
        for draft: TableEditDraft,
        capability: AppTableEditCapability
    ) -> String? {
        let missing = draft.missingRequiredCells(capability: capability)
        guard let first = missing.first else { return nil }
        let colNames = Array(
            Set(missing.filter { $0.insertedIndex == first.insertedIndex }.map(\.column.meta.name))
        ).sorted()
        return "待新增行 +\(first.insertedIndex + 1) 仍有未填写的非空列：\(colNames.joined(separator: "、"))"
    }

    private func clearTabChangePreview(tabId: String, closeDrawer: Bool) {
        tabRegistry.updateTableTab(id: tabId) {
            $0.changePreviewPlan = nil
            $0.changePreviewError = nil
            $0.isRefreshingChangePreview = false
            if closeDrawer {
                $0.isChangePreviewDrawerOpen = false
            }
        }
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
                password: password,
                sshPassword: sshPassword
            )
            refreshTasksAndAttention()
            await handleRowApplyOutcome(outcome, tabId: tabId, plan: plan)
        } catch {
            activeReviewError = error.localizedDescription
            statusMessage = error.localizedDescription
        }
    }

    private func handleRowApplyOutcome(
        _ outcome: AppRowApplyOutcome,
        tabId: String,
        plan: AppRowChangePlan
    ) async {
        activeReviewPlan = nil
        switch outcome {
        case let .committed(_, _, inserted, updated, deleted):
            tabRegistry.updateTableTab(id: tabId) {
                $0.editDraft.clearAll()
                $0.committedReadbackFailureDetail = nil
            }
            clearTabChangePreview(tabId: tabId, closeDrawer: true)
            statusMessage =
                "已提交到「\(profile.environmentTag.name)」：新增 \(inserted) · 修改 \(updated) · 删除 \(deleted)"
            await reloadTableTab(id: tabId)

        case let .committedReadbackFailed(_, _, inserted, updated, deleted, detail):
            tabRegistry.updateTableTab(id: tabId) {
                $0.editDraft.clearAll()
                $0.committedReadbackFailureDetail =
                    "已提交（新增 \(inserted) · 修改 \(updated) · 删除 \(deleted)），暂时无法刷新当前视图：\(detail)"
            }
            clearTabChangePreview(tabId: tabId, closeDrawer: true)

        case let .conflict(_, _, conflicts):
            markConflictsOnDraft(tabId: tabId, conflicts: conflicts)
            activeConflictPresentation = ActiveConflictPresentation(
                tabId: tabId,
                tableName: plan.target.objectName,
                conflicts: conflicts
            )

        case let .pendingVerification(_, _, verificationId, errorDetail):
            tabRegistry.updateTableTab(id: tabId) { $0.editDraft.clearAll() }
            clearTabChangePreview(tabId: tabId, closeDrawer: true)
            statusMessage = "连接已断开，提交结果待核实（已锁定本表写入）：\(errorDetail)"
            refreshVerificationsAndMenuBar()
            if let verif = openVerifications.first(where: { $0.verificationId == verificationId }) {
                activeProbeVerification = verif
                activeProbeResult = nil
                activeProbeError = nil
            }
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
