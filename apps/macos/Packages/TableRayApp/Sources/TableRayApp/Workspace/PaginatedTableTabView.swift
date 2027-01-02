import AppKit
import SwiftUI

enum PendingDraftNavigationAction {
    case stepPage(forward: Bool)
    case sort(columnName: String, currentSorts: [AppSortSpec])
    case applyFilters
    case clearFilters
    case quickFilter(columnName: String, value: AppTypedValue)
    case refresh

    var actionLabel: String {
        switch self {
        case .stepPage: "翻页"
        case .sort: "排序"
        case .applyFilters, .clearFilters, .quickFilter: "筛选"
        case .refresh: "刷新"
        }
    }
}

/// High-density paginated table document view with default-hidden multi-condition filter drawer (`⌘F`),
/// header-click sorting, row-number gutter, smart column widths, native in-grid staged insert rows,
/// `[数据 | 结构]` sub-view switcher, and unified single-row bottom footer.
public struct PaginatedTableTabView: View {
    @Bindable public var controller: ConnectedWorkspaceController
    public let tabId: String

    @State var filterDraftRows: [FilterDraftRow] = [FilterDraftRow()]
    @State var focusToken: UInt64 = 0
    @State var scrollToken: UInt64 = 0
    @State var pendingDraftGuardAction: PendingDraftNavigationAction?
    @State var previewDrawerHeight: CGFloat = 200
    @State var previewRefreshTask: Task<Void, Never>?
    @State var preferences = AppRuntime.shared.preferences

    public init(controller: ConnectedWorkspaceController, tabId: String) {
        self.controller = controller
        self.tabId = tabId
    }

    var tabState: TableTabDocumentState? {
        guard let item = controller.tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item
        else { return nil }
        return state
    }

    public var body: some View {
        if let state = tabState {
            GeometryReader { proxy in
                let maxDrawerHeight = max(100, min(380, proxy.size.height * 0.45))
                VStack(spacing: 0) {
                    topBanners(state: state)

                    switch state.subViewMode {
                    case .data:
                        gridBody(state: state)
                            .frame(minHeight: 80, maxHeight: .infinity)
                        if state.isChangePreviewDrawerOpen, state.editDraft.hasChanges {
                            TableChangePreviewDrawer(
                                state: state,
                                profile: controller.profile,
                                drawerHeight: $previewDrawerHeight,
                                maxDrawerHeight: maxDrawerHeight,
                                onClose: { closeSqlPreviewDrawer() },
                                onCopySql: { copyPreviewSql($0) },
                                onOpenInSqlTab: { openPreviewSqlInNewTab($0, state: state) },
                                onLocateGridRow: { row, col in locateGridRow(row, columnOrdinal: col) },
                                onRevertUpdatedCell: { row, col in revertCell(row: row, col: col) },
                                onToggleDeleteRow: { toggleDeleteRow($0) },
                                onRemoveInsertedRow: { removeInsertedRow(at: $0) }
                            )
                        }
                    case .structure, .indexes:
                        schemaSubViewContent(state: state)
                    }

                    Divider()
                    TableBottomFooterView(
                        state: state,
                        profile: controller.profile,
                        capabilityMatrix: controller.capabilityMatrix,
                        isApplying: controller.isApplyingRowPlan,
                        canDeleteSchemaSelection: canDeleteSelectedSchemaItem(state: state),
                        deleteSchemaHelpText: deleteSchemaItemHelpText(state: state),
                        onSelectSubView: { mode in
                            controller.tabRegistry.updateTableTab(id: tabId) { $0.subViewMode = mode }
                            if mode != .data {
                                Task { await controller.loadTableSchemaSnapshot(tabId: tabId) }
                            }
                        },
                        onSetDdlPopoverOpen: { open in setDdlPopoverOpen(open, state: state) },
                        onRefreshSchemaForDdl: { requestSchemaRefresh(state: state) },
                        onToggleFilter: { toggleFilterBar(forceOpen: nil) },
                        onToggleColumnVisibility: { colName, show in
                            toggleColumnVisibility(columnName: colName, show: show)
                        },
                        onShowAllColumns: {
                            controller.tabRegistry.updateTableTab(id: tabId) { $0.hiddenColumns.removeAll() }
                        },
                        onPrevPage: { requestDraftGuarded(.stepPage(forward: false), state: state) },
                        onNextPage: { requestDraftGuarded(.stepPage(forward: true), state: state) },
                        onRefresh: {
                            if state.subViewMode == .data {
                                requestDraftGuarded(.refresh, state: state)
                            } else {
                                requestSchemaRefresh(state: state)
                            }
                        },
                        onAppendInsertRow: state.editCapability?.editable == true
                            ? { appendInsertRow(state: state) }
                            : nil,
                        onDeleteSelectedRow: state.editCapability?.editable == true
                            ? { deleteSelectedRow(state: state) }
                            : nil,
                        onLocateFirstChange: { locateFirstChange(state: state) },
                        onUndoDraft: { undoDraft() },
                        onDiscardAllDrafts: { discardAllDrafts(state: state) },
                        onToggleSqlPreview: { toggleSqlPreviewDrawer(state: state) },
                        onSubmitDraft: { submitDraft(state: state) },
                        onAddSchemaColumn: { appendSchemaColumn(state: state) },
                        onAddSchemaIndex: { appendSchemaIndex(state: state) },
                        onDeleteSchemaSelection: { deleteSelectedSchemaItem(state: state) },
                        onLocateFirstSchemaChange: { locateFirstSchemaChange(state: state) },
                        onUndoSchemaDraft: { controller.undoSchemaDraft(tabId: tabId) },
                        onDiscardSchemaDraft: { controller.discardSchemaDraft(tabId: tabId) },
                        onSubmitDirectDdl: {
                            Task { await controller.applySingleTableDdl(tabId: tabId) }
                        },
                        ddlPreviewActions: makeDdlPreviewActions(state: state),
                        onEditTableProperties: {
                            Task { await controller.openTablePropertiesSheet(for: state.target) }
                        }
                    )
                    .fixedSize(horizontal: false, vertical: true)
                    .layoutPriority(1)
                }
                .frame(width: proxy.size.width, height: proxy.size.height)
            }
            .background(hiddenShortcutButtons)
            .onChange(of: tabId, initial: true) { _, _ in
                syncDraftsFromState()
            }
            .onChange(of: state.editDraft) { _, newDraft in
                if !newDraft.hasChanges {
                    if state.isChangePreviewDrawerOpen {
                        closeSqlPreviewDrawer()
                    }
                } else if state.isChangePreviewDrawerOpen {
                    schedulePreviewRefresh()
                }
            }
            .alert(
                draftGuardAlertTitle,
                isPresented: draftGuardAlertBinding,
                actions: { draftGuardAlertActions(state: state) },
                message: { Text(draftGuardAlertMessage(state: state)) }
            )
        }
    }
}

private extension PaginatedTableTabView {
    @ViewBuilder
    func topBanners(state: TableTabDocumentState) -> some View {
        if state.subViewMode == .data, state.isFilterBarVisible {
            TableFilterDrawerView(
                columns: state.columns,
                rows: $filterDraftRows,
                onApply: { requestDraftGuarded(.applyFilters, state: state) },
                onClear: { requestDraftGuarded(.clearFilters, state: state) },
                onClose: { toggleFilterBar(forceOpen: false) }
            )
            Divider()
        }

        if state.subViewMode == .data, case let .unstableNoPrimaryKey(notice) = state.stability {
            unstablePrimaryKeyBanner(notice: notice)
            Divider()
        }

        if state.subViewMode == .data, let readbackFail = state.committedReadbackFailureDetail {
            TableCommittedReadbackFailedBanner(detail: readbackFail) {
                Task { await controller.reloadTableTab(id: tabId) }
            }
            Divider()
        }

        if state.subViewMode != .data, let notice = state.externalSchemaNotice {
            externalSchemaNoticeBanner(notice: notice, state: state)
            Divider()
        }
    }

    private var hiddenShortcutButtons: some View {
        ZStack {
            Button("") { toggleFilterBar(forceOpen: nil) }
                .keyboardShortcut("f", modifiers: .command)
            Button("") {
                guard let state = tabState else { return }
                if state.subViewMode == .data, state.editDraft.hasChanges {
                    toggleSqlPreviewDrawer(state: state)
                } else if state.subViewMode != .data, state.schemaDraft.hasChanges {
                    setDdlPreviewPopoverOpen(!state.isDdlPreviewPopoverOpen)
                }
            }
            .keyboardShortcut("p", modifiers: [.command, .shift])
            Button("") {
                guard let state = tabState else { return }
                if state.subViewMode == .data, state.editDraft.hasChanges {
                    guard controller.capabilityMatrix?.rowEdit.isExecutableOrVerifiable
                        ?? (controller.profile.safetyProfile != .readOnlyGuard)
                    else { return }
                    submitDraft(state: state)
                } else if state.subViewMode != .data, state.schemaDraft.hasChanges {
                    guard controller.capabilityMatrix?.singleTableDdl.isExecutableOrVerifiable
                        ?? (controller.profile.safetyProfile != .readOnlyGuard)
                    else { return }
                    handleSchemaReturnShortcut(state: state)
                }
            }
            .keyboardShortcut(.return, modifiers: .command)
            Button("") {
                guard let state = tabState else { return }
                if state.subViewMode == .data, state.editDraft.hasChanges {
                    discardAllDrafts(state: state)
                } else if state.subViewMode != .data, state.schemaDraft.hasChanges {
                    controller.discardSchemaDraft(tabId: tabId)
                }
            }
            .keyboardShortcut("z", modifiers: [.command, .option])
            Button("") {
                guard let state = tabState else { return }
                switch state.subViewMode {
                case .data:
                    if state.editCapability?.editable == true {
                        appendInsertRow(state: state)
                    }
                case .structure:
                    appendSchemaColumn(state: state)
                case .indexes:
                    appendSchemaIndex(state: state)
                }
            }
            .keyboardShortcut("n", modifiers: [.command, .shift])
        }
        .frame(width: 0, height: 0)
        .opacity(0)
        .accessibilityHidden(true)
    }

    private func unstablePrimaryKeyBanner(notice: String) -> some View {
        HStack(spacing: SemanticTokens.spacingXS) {
            Image(systemName: "info.circle.fill")
                .foregroundStyle(SemanticTokens.warningAccent)
            Text(notice)
                .font(.caption)
            Spacer()
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 5)
        .background(SemanticTokens.bannerWarningSurface)
    }

    @ViewBuilder
    private func gridBody(state: TableTabDocumentState) -> some View {
        switch state.displayState {
        case .empty:
            if state.editDraft.insertedRows.isEmpty {
                StateBannerView(
                    state: .empty,
                    primaryActionTitle: state.editCapability?.editable == true ? "+ 新增第一行" : nil,
                    onPrimaryAction: state.editCapability?.editable == true
                        ? { appendInsertRow(state: state) }
                        : nil,
                    onRetry: { Task { await controller.reloadTableTab(id: tabId) } }
                )
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                makeGridView(state: state)
            }
        case .permissionDenied, .disconnected:
            StateBannerView(state: state.displayState) {
                Task { await controller.reloadTableTab(id: tabId) }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .normal, .loadingRetainingPrevious, .truncated:
            VStack(spacing: 0) {
                if case .loadingRetainingPrevious = state.displayState {
                    StateBannerView(state: state.displayState) {}
                }
                makeGridView(state: state)
            }
        }
    }

    private func makeGridView(state: TableTabDocumentState) -> some View {
        let canEdit = state.editCapability?.editable == true
        return GridTableViewRepresentable(
            columns: state.columns,
            rows: state.rows,
            selectedRowIndex: state.selectedRowIndex,
            selectedColumnIndex: state.selectedColumnIndex,
            focusRestoreToken: focusToken,
            scrollToSelectionToken: scrollToken,
            pageOffset: state.pageOffset,
            showRowNumbers: true,
            hiddenColumns: state.hiddenColumns,
            savedColumnWidths: state.columnWidths,
            activeSort: state.sorts.first,
            gridFontSize: preferences.gridFontSize,
            rowHeight: preferences.gridRowDensity.rowHeight,
            editDraft: state.editDraft,
            editCapability: state.editCapability,
            onSelectCell: { selectCell(row: $0, col: $1) },
            onSpacePressed: { controller.isInspectorOpen.toggle() },
            onEscapePressed: { handleEscape(state: state) },
            onColumnHeaderClick: { requestDraftGuarded(.sort(columnName: $0, currentSorts: state.sorts), state: state)
            },
            onColumnWidthChanged: { colName, width in
                controller.tabRegistry.updateTableTab(id: tabId) { $0.columnWidths[colName] = width }
            },
            onSelectionIndexesChanged: { indexes in
                controller.tabRegistry.updateTableTab(id: tabId) { $0.selectedRowIndexes = indexes }
            },
            onCopyCell: { row, col in copyCellLosslessly(row: row, col: col) },
            onCopyRowAsJson: { copyRowAsJson(state: state, rowIndex: $0) },
            onCopyRowsAs: { rowIndices, format in
                Task { await controller.copyTableRowsAs(tabId: tabId, rowIndices: rowIndices, format: format) }
            },
            canCopyAsSqlUpdate: !state.pkColumns.isEmpty,
            onFilterByCellValue: { requestDraftGuarded(.quickFilter(columnName: $0, value: $1), state: state) },
            onEditCell: canEdit ? { openEditor(row: $0, col: $1) } : nil,
            onCommitInlineValue: canEdit ? { commitInline(row: $0, col: $1, val: $2) } : nil,
            onSetNullCell: canEdit ? { setQuickSentinel(row: $0, col: $1, value: .null) } : nil,
            onSetEmptyCell: canEdit ? { setQuickSentinel(row: $0, col: $1, value: .emptyString) } : nil,
            onSetDefaultCell: canEdit ? { setQuickSentinel(row: $0, col: $1, value: .dbDefault) } : nil,
            onRevertCell: canEdit ? { revertCell(row: $0, col: $1) } : nil,
            onToggleDeleteRow: canEdit ? { toggleDeleteRow($0) } : nil,
            onRemoveInsertedRow: canEdit ? { removeInsertedRow(at: $0) } : nil,
            onDuplicateRow: canEdit ? { duplicateGridRow($0, state: state) } : nil,
            onAppendInsertRow: canEdit ? { appendInsertRow(state: state) } : nil,
            onPasteTsv: canEdit ? { controller.handlePasteIntoTable(tabId: tabId, tsvText: $0) } : nil,
            onUndoDraft: canEdit ? { undoDraft() } : nil
        )
    }
}
