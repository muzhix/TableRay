import Foundation

/// Selection state, direction reversal reset, rename adjudication, metadata filtering,
/// offline snapshot loading, and deterministic `MigrationPlan` computation for `SchemaCompareViewModel`.
public extension SchemaCompareViewModel {
    var selectionStats: SchemaCompareSelectionStats {
        guard let diff else {
            return SchemaCompareSelectionStats(
                totalSelected: 0, added: 0, modified: 0, deleted: 0, renamed: 0, unhandledOrUncovered: 0
            )
        }
        var standardAdded = 0
        var standardModified = 0
        var standardDeleted = 0
        for item in diff.allItems where selectedItemIds.contains(item.diffItemId) {
            if hideMetadataOnly, item.isMetadataOnly { continue }
            switch item.category {
            case .addition: standardAdded += 1
            case .modification: standardModified += 1
            case .deletion: standardDeleted += 1
            }
        }
        var splitAdded = 0
        var splitDeleted = 0
        var splitUnselected = 0
        var renamed = 0
        var unresolvedRenameCount = 0
        for cand in diff.renameCandidates {
            switch renameDecisions[cand.candidateId] ?? .unresolved {
            case .renameColumn:
                if selectedItemIds.contains(cand.renameDiffItemId) {
                    renamed += 1
                } else {
                    splitUnselected += 1
                }
            case .separateDropAndAdd:
                if selectedItemIds.contains(cand.separateAddDiffItemId) {
                    splitAdded += 1
                } else {
                    splitUnselected += 1
                }
                if selectedItemIds.contains(cand.separateDropDiffItemId) {
                    splitDeleted += 1
                } else {
                    splitUnselected += 1
                }
            case .unresolved:
                unresolvedRenameCount += 1
            }
        }
        let added = standardAdded + splitAdded
        let modified = standardModified
        let deleted = standardDeleted + splitDeleted
        let unhandled: Int = if let plan {
            plan.unselectedItems.count
                + plan.unresolvedRenames.count
                + plan.uncoveredItems.count
                + plan.permissionGaps.count
        } else {
            max(0, diff.allItems.count - (standardAdded + standardModified + standardDeleted))
                + splitUnselected
                + unresolvedRenameCount
                + diff.unsupportedOrUncovered.count
                + diff.permissionGaps.count
        }
        return SchemaCompareSelectionStats(
            totalSelected: added + modified + deleted + renamed,
            added: added,
            modified: modified,
            deleted: deleted,
            renamed: renamed,
            unhandledOrUncovered: unhandled
        )
    }

    /// Reverses desired <-> target direction, recomputes diff, and strictly clears ALL selections,
    /// rename decisions, and stale SQL previews (`plan-m5.md §3.5.2`).
    func reverseDirection() {
        swap(&desiredConnectionId, &targetConnectionId)
        swap(&desiredDatabase, &targetDatabase)
        swap(&desiredSchema, &targetSchema)
        swap(&desiredSnapshot, &targetSnapshot)

        selectedItemIds.removeAll()
        renameDecisions.removeAll()
        plan = nil
        activeSelection = nil
        errorMessage = nil

        if desiredSnapshot != nil, targetSnapshot != nil {
            recomputeDiffAndPlan(applyDefaults: false)
            statusBanner = (
                message: "方向已反转，已清空全部勾选与裁决，请重新核对目标端变化。",
                isWarning: true
            )
        } else {
            statusBanner = (
                message: "方向已反转，请选择并采集两端结构快照。",
                isWarning: false
            )
        }
    }

    /// Toggling "隐藏仅元数据差异" ON immediately deselects every metadata-only item and excludes it
    /// from the plan; toggling OFF restores visibility WITHOUT re-selecting those items.
    func setHideMetadataOnly(_ hidden: Bool) {
        hideMetadataOnly = hidden
        if hidden, let diff {
            for item in diff.allItems where item.isMetadataOnly {
                selectedItemIds.remove(item.diffItemId)
            }
        }
        rebuildMigrationPlan()
    }

    func toggleDiffItemSelection(_ diffItemId: String) {
        if selectedItemIds.contains(diffItemId) {
            selectedItemIds.remove(diffItemId)
        } else {
            selectedItemIds.insert(diffItemId)
        }
        rebuildMigrationPlan()
    }

    /// Table-level parent checkbox ONLY selects `Low`-risk non-deletion items;
    /// it NEVER auto-selects deletions or unresolved rename candidates (`plan-m5.md §3.5.2`).
    func toggleTableLowRiskItems(tableKey: String) {
        guard let diff else { return }
        let eligible = diff.allItems.filter { item in
            item.tableKey == tableKey
                && item.riskLevel == .low
                && item.category != .deletion
                && (!hideMetadataOnly || !item.isMetadataOnly)
        }
        guard !eligible.isEmpty else { return }
        let allSelected = eligible.allSatisfy { selectedItemIds.contains($0.diffItemId) }
        for item in eligible {
            if allSelected {
                selectedItemIds.remove(item.diffItemId)
            } else {
                selectedItemIds.insert(item.diffItemId)
            }
        }
        rebuildMigrationPlan()
    }

    func setRenameDecision(candidate: AppRenameCandidate, decision: AppRenameDecision) {
        renameDecisions[candidate.candidateId] = decision
        selectedItemIds.remove(candidate.renameDiffItemId)
        selectedItemIds.remove(candidate.separateAddDiffItemId)
        selectedItemIds.remove(candidate.separateDropDiffItemId)
        switch decision {
        case .renameColumn:
            selectedItemIds.insert(candidate.renameDiffItemId)
        case .separateDropAndAdd:
            // Separate mode leaves DropColumn unchecked by default for safety.
            selectedItemIds.insert(candidate.separateAddDiffItemId)
        case .unresolved:
            break
        }
        rebuildMigrationPlan()
    }

    func setPgIndexConcurrently(_ enabled: Bool) {
        pgIndexConcurrently = enabled
        rebuildMigrationPlan()
    }

    /// Loads two offline `DatabaseSchemaSnapshot` JSON payloads directly (used by golden parity tests & offline diff).
    func loadOfflineSnapshots(desiredJson: String, targetJson: String) throws {
        let desired = try engine.loadSchemaSnapshotFromJson(desiredJson)
        let target = try engine.loadSchemaSnapshotFromJson(targetJson)
        bindingMode = .offlineSnapshots
        desiredSnapshot = desired
        targetSnapshot = target
        desiredDatabase = desired.endpoint.database
        targetDatabase = target.endpoint.database
        desiredSchema = desired.endpoint.schema ?? ""
        targetSchema = target.endpoint.schema ?? ""
        focusedTableName = desired.scope.singleTableName
        isConfigStale = false
        staleConfigDetail = nil
        recomputeDiffAndPlan(applyDefaults: true)
    }

    func recomputeDiffAndPlan(applyDefaults: Bool) {
        guard let desiredSnapshot, let targetSnapshot else { return }
        do {
            let computed = try engine.diffSchemaSnapshots(
                desiredSnapshotJson: desiredSnapshot.snapshotJson,
                targetSnapshotJson: targetSnapshot.snapshotJson,
                filterMetadataOnly: false
            )
            diff = computed
            errorMessage = nil
            if applyDefaults {
                selectedItemIds = Set(
                    computed.allItems
                        .filter { $0.defaultSelected && (!hideMetadataOnly || !$0.isMetadataOnly) }
                        .map(\.diffItemId)
                )
                renameDecisions = Dictionary(
                    uniqueKeysWithValues: computed.renameCandidates.map { ($0.candidateId, .unresolved) }
                )
            }
            if activeSelection == nil {
                if let firstRename = computed.renameCandidates.first {
                    activeSelection = .renameCandidate(firstRename.candidateId)
                } else if let firstItem = computed.allItems.first {
                    activeSelection = .diffItem(firstItem.diffItemId)
                }
            }
            rebuildMigrationPlan()
        } catch {
            diff = nil
            plan = nil
            errorMessage = error.localizedDescription
        }
    }

    func rebuildMigrationPlan() {
        guard let desiredSnapshot, let targetSnapshot, let req = buildMigrationPlanRequest() else {
            plan = nil
            return
        }
        do {
            // Stateless interactive preview prevents SQLite `change_plans` bloat on every checkbox click (`E-08`).
            plan = try engine.previewMigrationPlan(
                desiredSnapshotJson: desiredSnapshot.snapshotJson,
                targetSnapshotJson: targetSnapshot.snapshotJson,
                request: req
            )
            errorMessage = nil
        } catch {
            plan = nil
            errorMessage = error.localizedDescription
        }
    }

    /// Freezes & persists an immutable `MigrationPlan` right before export (Protected/ReadOnlyGuard stays memory-only).
    func freezePlanForExport() throws -> AppMigrationPlan? {
        guard let desiredSnapshot, let targetSnapshot, let req = buildMigrationPlanRequest() else {
            return nil
        }
        let frozen = try engine.prepareMigrationPlan(
            desiredSnapshotJson: desiredSnapshot.snapshotJson,
            targetSnapshotJson: targetSnapshot.snapshotJson,
            request: req
        )
        plan = frozen
        return frozen
    }

    private func buildMigrationPlanRequest() -> AppMigrationPlanRequest? {
        guard let diff else { return nil }
        let decisions = diff.renameCandidates.map { cand in
            AppRenameDecisionEntry(
                candidateId: cand.candidateId,
                decision: renameDecisions[cand.candidateId] ?? .unresolved
            )
        }
        return AppMigrationPlanRequest(
            bindingMode: bindingMode,
            selectedItemIds: selectedItemIds.sorted(),
            renameDecisions: decisions,
            filterMetadataOnly: hideMetadataOnly,
            pgIndexConcurrently: pgIndexConcurrently
        )
    }
}
