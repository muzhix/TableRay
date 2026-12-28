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
            VStack(spacing: 0) {
                topBanners(state: state)

                switch state.subViewMode {
                case .data:
                    gridBody(state: state)
                case .structure:
                    TableStructureReadonlyView(state: state)
                }

                Divider()
                TableBottomFooterView(
                    state: state,
                    onSelectSubView: { mode in
                        controller.tabRegistry.updateTableTab(id: tabId) { $0.subViewMode = mode }
                    },
                    onToggleFilter: { toggleFilterBar(forceOpen: nil) },
                    onToggleColumnVisibility: { colName, show in
                        toggleColumnVisibility(columnName: colName, show: show)
                    },
                    onShowAllColumns: {
                        controller.tabRegistry.updateTableTab(id: tabId) { $0.hiddenColumns.removeAll() }
                    },
                    onPrevPage: { requestDraftGuarded(.stepPage(forward: false), state: state) },
                    onNextPage: { requestDraftGuarded(.stepPage(forward: true), state: state) },
                    onRefresh: { requestDraftGuarded(.refresh, state: state) },
                    onAppendInsertRow: state.editCapability?.editable == true
                        ? { appendInsertRow(state: state) }
                        : nil
                )
            }
            .background(hiddenShortcutButtons)
            .onChange(of: tabId, initial: true) { _, _ in
                syncDraftsFromState()
            }
            .alert(
                draftGuardAlertTitle,
                isPresented: draftGuardAlertBinding,
                actions: { draftGuardAlertActions(state: state) },
                message: { Text(draftGuardAlertMessage(state: state)) }
            )
        }
    }

    @ViewBuilder
    private func topBanners(state: TableTabDocumentState) -> some View {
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

        if state.subViewMode == .data, state.editDraft.hasChanges {
            TableStagedEditDraftBanner(
                state: state,
                onAppendInsertRow: { appendInsertRow(state: state) },
                onLocateInsertedRow: { locateFirstInsertedRow(state: state) },
                onUndo: { undoDraft() },
                onDiscardAll: { discardAllDrafts(state: state) },
                onOpenReview: { openReview(state: state) }
            )
            Divider()
        }
    }

    private var hiddenShortcutButtons: some View {
        ZStack {
            Button("") { toggleFilterBar(forceOpen: nil) }
                .keyboardShortcut("f", modifiers: .command)
            Button("") {
                if let state = tabState { openReview(state: state) }
            }
            .keyboardShortcut("p", modifiers: [.command, .shift])
            Button("") {
                guard let state = tabState else { return }
                if state.subViewMode == .data, state.editCapability?.editable == true {
                    appendInsertRow(state: state)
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
        .background(SemanticTokens.controlBackground)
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
            onCopyCell: { row, col in copyCellLosslessly(row: row, col: col) },
            onCopyRowAsJson: { copyRowAsJson(state: state, rowIndex: $0) },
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
