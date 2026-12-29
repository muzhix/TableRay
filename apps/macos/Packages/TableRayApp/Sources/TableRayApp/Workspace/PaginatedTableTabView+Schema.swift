import SwiftUI

/// Schema & Index subview builders, draft actions, locate/revert handlers, and schema refresh guard
/// extracted from `PaginatedTableTabView` (`docs/schema-views-unification-redesign.md`).
extension PaginatedTableTabView {
    @ViewBuilder
    func schemaSubViewContent(
        state: TableTabDocumentState,
        maxDrawerHeight: CGFloat
    ) -> some View {
        let canEdit = controller.profile.safetyProfile != .readOnlyGuard
        switch state.subViewMode {
        case .structure:
            structureSubViewContent(state: state, canEdit: canEdit, maxDrawerHeight: maxDrawerHeight)
        case .indexes:
            indexSubViewContent(state: state, canEdit: canEdit, maxDrawerHeight: maxDrawerHeight)
        case .data:
            EmptyView()
        }
    }

    @ViewBuilder
    private func structureSubViewContent(
        state: TableTabDocumentState,
        canEdit: Bool,
        maxDrawerHeight: CGFloat
    ) -> some View {
        TableStructureGridView(
            state: state,
            canEdit: canEdit,
            filterText: structureFilterBinding(state: state),
            isFilterVisible: state.isStructureFilterVisible,
            scrollToken: scrollToken,
            focusToken: focusToken,
            onCloseFilter: { closeSchemaFilter(isStructure: true) },
            onRefresh: { requestSchemaRefresh(state: state) },
            onSelectCell: { row, col in
                controller.tabRegistry.updateTableTab(id: tabId) {
                    $0.selectedStructureRowIndex = row
                    $0.selectedStructureColumnIndex = col
                }
            },
            onColumnWidthChanged: { key, width in
                controller.tabRegistry.updateTableTab(id: tabId) { $0.columnWidths[key] = width }
            },
            onSpacePressed: { controller.isInspectorOpen.toggle() },
            onEscapePressed: { handleEscape(state: state) },
            onMutateDraft: { controller.mutateSchemaDraft(tabId: tabId, $0) },
            onUndoDraft: { controller.undoSchemaDraft(tabId: tabId) },
            onDeleteSelected: { deleteSelectedSchemaItem(state: state) },
            onAddColumn: { appendSchemaColumn(state: state) },
            onEditTableProperties: {
                Task { await controller.openTablePropertiesSheet(for: state.target) }
            }
        )
        .frame(minHeight: 80, maxHeight: .infinity)
        if state.isDdlPreviewDrawerOpen, state.schemaDraft.hasChanges {
            ddlPreviewDrawer(state: state, maxDrawerHeight: maxDrawerHeight)
        }
    }

    @ViewBuilder
    private func indexSubViewContent(
        state: TableTabDocumentState,
        canEdit: Bool,
        maxDrawerHeight: CGFloat
    ) -> some View {
        TableIndexGridView(
            state: state,
            canEdit: canEdit,
            filterText: indexFilterBinding(state: state),
            isFilterVisible: state.isIndexFilterVisible,
            scrollToken: scrollToken,
            focusToken: focusToken,
            onCloseFilter: { closeSchemaFilter(isStructure: false) },
            onRefresh: { requestSchemaRefresh(state: state) },
            onSelectCell: { row, col in
                controller.tabRegistry.updateTableTab(id: tabId) {
                    $0.selectedIndexRowIndex = row
                    $0.selectedIndexColumnIndex = col
                }
            },
            onColumnWidthChanged: { key, width in
                controller.tabRegistry.updateTableTab(id: tabId) { $0.columnWidths[key] = width }
            },
            onSpacePressed: { controller.isInspectorOpen.toggle() },
            onEscapePressed: { handleEscape(state: state) },
            onMutateDraft: { controller.mutateSchemaDraft(tabId: tabId, $0) },
            onUndoDraft: { controller.undoSchemaDraft(tabId: tabId) },
            onDeleteSelected: { deleteSelectedSchemaItem(state: state) },
            onAddIndex: { appendSchemaIndex(state: state) }
        )
        .frame(minHeight: 80, maxHeight: .infinity)
        if state.isDdlPreviewDrawerOpen, state.schemaDraft.hasChanges {
            ddlPreviewDrawer(state: state, maxDrawerHeight: maxDrawerHeight)
        }
    }

    func structureFilterBinding(state: TableTabDocumentState) -> Binding<String> {
        Binding(
            get: { state.structureFilterText },
            set: { value in
                controller.tabRegistry.updateTableTab(id: tabId) { $0.structureFilterText = value }
            }
        )
    }

    func indexFilterBinding(state: TableTabDocumentState) -> Binding<String> {
        Binding(
            get: { state.indexFilterText },
            set: { value in
                controller.tabRegistry.updateTableTab(id: tabId) { $0.indexFilterText = value }
            }
        )
    }

    func closeSchemaFilter(isStructure: Bool) {
        controller.tabRegistry.updateTableTab(id: tabId) { tab in
            if isStructure {
                tab.isStructureFilterVisible = false
            } else {
                tab.isIndexFilterVisible = false
            }
        }
        focusToken &+= 1
    }

    func setDdlPopoverOpen(_ open: Bool, state: TableTabDocumentState) {
        controller.tabRegistry.updateTableTab(id: tabId) { $0.isDdlPopoverOpen = open }
        if open, state.schemaSnapshot == nil, !state.isLoadingSchema {
            Task { await controller.loadTableSchemaSnapshot(tabId: tabId) }
        }
    }

    func requestSchemaRefresh(state: TableTabDocumentState) {
        if state.schemaDraft.hasChanges {
            controller.pendingSchemaRefreshTabId = tabId
        } else {
            Task { await controller.loadTableSchemaSnapshot(tabId: tabId, forceRefresh: true) }
        }
    }

    func appendSchemaColumn(state: TableTabDocumentState) {
        guard controller.profile.safetyProfile != .readOnlyGuard else { return }
        let defaultType = controller.profile.dialect == .mysql84 ? "varchar(255)" : "text"
        controller.mutateSchemaDraft(tabId: tabId) { draft in
            draft.addColumns.append(AppDraftAddColumn(dataType: defaultType))
        }
        let existingCount = filteredStructureColumns(in: state).count
        let newRowIdx = existingCount + state.schemaDraft.addColumns.count
        controller.tabRegistry.updateTableTab(id: tabId) {
            $0.selectedStructureRowIndex = newRowIdx
            $0.selectedStructureColumnIndex = 1
        }
        scrollToken &+= 1
        focusToken &+= 1
    }

    func appendSchemaIndex(state: TableTabDocumentState) {
        guard controller.profile.safetyProfile != .readOnlyGuard else { return }
        let method = controller.profile.dialect == .mysql84 ? "BTREE" : "btree"
        controller.mutateSchemaDraft(tabId: tabId) { draft in
            draft.addIndexes.append(AppDraftAddIndex(method: method))
        }
        let existingCount = filteredIndexes(in: state).count
        let newRowIdx = existingCount + state.schemaDraft.addIndexes.count
        controller.tabRegistry.updateTableTab(id: tabId) {
            $0.selectedIndexRowIndex = newRowIdx
            $0.selectedIndexColumnIndex = 1
        }
        scrollToken &+= 1
        focusToken &+= 1
    }

    func canDeleteSelectedSchemaItem(state: TableTabDocumentState) -> Bool {
        guard controller.profile.safetyProfile != .readOnlyGuard else { return false }
        switch state.subViewMode {
        case .structure:
            guard let row = state.selectedStructureRowIndex else { return false }
            let existing = filteredStructureColumns(in: state)
            if row >= 0, row < existing.count {
                return !existing[row].isPrimaryKey
            }
            let addedIdx = row - existing.count
            return addedIdx >= 0 && addedIdx < state.schemaDraft.addColumns.count
        case .indexes:
            guard let row = state.selectedIndexRowIndex else { return false }
            let existing = filteredIndexes(in: state)
            if row >= 0, row < existing.count {
                return existing[row].kind != .primary
            }
            let addedIdx = row - existing.count
            return addedIdx >= 0 && addedIdx < state.schemaDraft.addIndexes.count
        case .data:
            return false
        }
    }

    func deleteSchemaItemHelpText(state: TableTabDocumentState) -> String {
        switch state.subViewMode {
        case .structure:
            if let row = state.selectedStructureRowIndex {
                let existing = filteredStructureColumns(in: state)
                if row >= 0, row < existing.count, existing[row].isPrimaryKey {
                    return "主键列不支持在此删除"
                }
            }
            return "标记删除当前列或移除新增列 (⌘⌫)"
        case .indexes:
            if let row = state.selectedIndexRowIndex {
                let existing = filteredIndexes(in: state)
                if row >= 0, row < existing.count, existing[row].kind == .primary {
                    return "主键索引不支持在此删除"
                }
            }
            return "标记删除当前索引或移除新增索引 (⌘⌫)"
        case .data:
            return ""
        }
    }

    func deleteSelectedSchemaItem(state: TableTabDocumentState) {
        guard canDeleteSelectedSchemaItem(state: state) else { return }
        switch state.subViewMode {
        case .structure:
            guard let row = state.selectedStructureRowIndex else { return }
            let existing = filteredStructureColumns(in: state)
            if row >= 0, row < existing.count {
                let col = existing[row]
                controller.mutateSchemaDraft(tabId: tabId) {
                    _ = SchemaDraftHelpers.toggleDropColumn(in: &$0, column: col)
                }
            } else {
                let addedIdx = row - existing.count
                guard addedIdx >= 0, addedIdx < state.schemaDraft.addColumns.count else { return }
                let addId = state.schemaDraft.addColumns[addedIdx].id
                controller.mutateSchemaDraft(tabId: tabId) {
                    SchemaDraftHelpers.removeAddedColumn(in: &$0, id: addId)
                }
            }
        case .indexes:
            guard let row = state.selectedIndexRowIndex else { return }
            let existing = filteredIndexes(in: state)
            if row >= 0, row < existing.count {
                let idx = existing[row]
                controller.mutateSchemaDraft(tabId: tabId) {
                    _ = SchemaDraftHelpers.toggleDropIndex(in: &$0, index: idx)
                }
            } else {
                let addedIdx = row - existing.count
                guard addedIdx >= 0, addedIdx < state.schemaDraft.addIndexes.count else { return }
                let addId = state.schemaDraft.addIndexes[addedIdx].id
                controller.mutateSchemaDraft(tabId: tabId) {
                    $0.addIndexes.removeAll { $0.id == addId }
                }
            }
        case .data:
            break
        }
    }

    func locateFirstSchemaChange(state: TableTabDocumentState) {
        if let step = state.ddlPreviewPlan?.steps.first {
            locateSchemaStep(step, state: state)
            return
        }
        let hasColumnDraft = !state.schemaDraft.addColumns.isEmpty
            || !state.schemaDraft.alterColumns.isEmpty
            || !state.schemaDraft.dropColumns.isEmpty
        if hasColumnDraft {
            controller.tabRegistry.updateTableTab(id: tabId) { $0.subViewMode = .structure }
        } else if !state.schemaDraft.addIndexes.isEmpty || !state.schemaDraft.dropIndexes.isEmpty {
            controller.tabRegistry.updateTableTab(id: tabId) { $0.subViewMode = .indexes }
        }
    }

    func locateSchemaStep(_ step: AppDdlPlanStep, state: TableTabDocumentState) {
        if step.targetKind == .alterTable {
            Task { await controller.openTablePropertiesSheet(for: state.target) }
            return
        }
        if step.targetKind.isIndexTarget {
            let existing = state.schemaSnapshot?.indexes ?? []
            var targetRow: Int?
            if step.targetKind == .dropIndex {
                targetRow = existing.firstIndex { $0.name == step.targetName }
            } else if let idx = state.schemaDraft.addIndexes.firstIndex(where: { $0.name == step.targetName }) {
                targetRow = existing.count + idx
            }
            controller.tabRegistry.updateTableTab(id: tabId) {
                $0.subViewMode = .indexes
                $0.indexFilterText = ""
                $0.selectedIndexRowIndex = targetRow
                $0.selectedIndexColumnIndex = 1
            }
        } else {
            let existing = state.schemaSnapshot?.columns ?? []
            var targetRow: Int?
            if step.targetKind == .addColumn {
                if let idx = state.schemaDraft.addColumns.firstIndex(where: { $0.name == step.targetName }) {
                    targetRow = existing.count + idx
                }
            } else {
                targetRow = existing.firstIndex { $0.name == step.targetName }
            }
            controller.tabRegistry.updateTableTab(id: tabId) {
                $0.subViewMode = .structure
                $0.structureFilterText = ""
                $0.selectedStructureRowIndex = targetRow
                $0.selectedStructureColumnIndex = 1
            }
        }
        scrollToken &+= 1
        focusToken &+= 1
    }

    func toggleDdlPreviewDrawer() {
        controller.tabRegistry.updateTableTab(id: tabId) { $0.isDdlPreviewDrawerOpen.toggle() }
        controller.refreshDdlPreview(tabId: tabId)
    }

    func handleSchemaReturnShortcut(state: TableTabDocumentState) {
        let canDirect = state.ddlPreviewPlan?.eligibility == .executableAllowed
            && controller.profile.safetyProfile == .standard
        if canDirect {
            Task { await controller.applySingleTableDdl(tabId: tabId) }
        } else {
            controller.tabRegistry.updateTableTab(id: tabId) { $0.isDdlPreviewDrawerOpen = true }
            controller.refreshDdlPreview(tabId: tabId)
        }
    }

    func ddlPreviewDrawer(
        state: TableTabDocumentState,
        maxDrawerHeight: CGFloat
    ) -> some View {
        TableDdlPreviewDrawer(
            state: state,
            profile: controller.profile,
            drawerHeight: $ddlDrawerHeight,
            maxDrawerHeight: maxDrawerHeight,
            onClose: {
                controller.tabRegistry.updateTableTab(id: tabId) { $0.isDdlPreviewDrawerOpen = false }
            },
            onCopySql: { copyPreviewSql($0) },
            onOpenInSqlTab: { openPreviewSqlInNewTab($0, state: state) },
            onApplyAllowed: { confirmText in
                Task {
                    await controller.applySingleTableDdl(
                        tabId: tabId,
                        protectedConfirmationText: confirmText
                    )
                }
            },
            onLocateStep: { step in locateSchemaStep(step, state: state) },
            onRevertStep: { step in
                controller.mutateSchemaDraft(tabId: tabId) {
                    $0.revertStep(kind: step.targetKind, targetName: step.targetName)
                }
            }
        )
    }

    private func filteredStructureColumns(in state: TableTabDocumentState) -> [AppColumnSchemaSpec] {
        guard let snap = state.schemaSnapshot else { return [] }
        let query = state.structureFilterText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !query.isEmpty else { return snap.columns }
        return snap.columns.filter { col in
            let alter = state.schemaDraft.alterColumns.first { $0.originalName == col.name }
            return (alter?.newName ?? col.name).lowercased().contains(query)
                || (alter?.dataType ?? col.dataType).lowercased().contains(query)
                || (alter?.comment ?? col.comment ?? "").lowercased().contains(query)
        }
    }

    private func filteredIndexes(in state: TableTabDocumentState) -> [AppIndexSchemaSpec] {
        guard let snap = state.schemaSnapshot else { return [] }
        let query = state.indexFilterText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !query.isEmpty else { return snap.indexes }
        return snap.indexes.filter { idx in
            idx.name.lowercased().contains(query)
                || idx.keyParts.contains { ($0.columnName ?? $0.expression ?? "").lowercased().contains(query) }
        }
    }
}
