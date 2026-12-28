import AppKit
import SwiftUI

/// Preview drawer, submission, and draft-navigation actions for `PaginatedTableTabView`.
extension PaginatedTableTabView {
    func locateFirstChange(state: TableTabDocumentState) {
        if !state.editDraft.insertedRows.isEmpty {
            locateGridRow(state.rows.count, columnOrdinal: nil)
            return
        }
        let sortedKeys = state.editDraft.updatedCells.keys
            .sorted { ($0.rowIndex, $0.columnOrdinal) < ($1.rowIndex, $1.columnOrdinal) }
        if let firstKey = sortedKeys.first {
            locateGridRow(firstKey.rowIndex, columnOrdinal: firstKey.columnOrdinal)
        } else if let firstDel = state.editDraft.deletedRowIndices.min() {
            locateGridRow(firstDel, columnOrdinal: nil)
        }
    }

    func locateGridRow(_ gridRow: Int, columnOrdinal: Int?) {
        controller.tabRegistry.updateTableTab(id: tabId) { tab in
            tab.selectedRowIndex = gridRow
            if let columnOrdinal {
                tab.selectedColumnIndex = columnOrdinal
            }
        }
        scrollToken &+= 1
        focusToken &+= 1
    }

    func deleteSelectedRow(state: TableTabDocumentState) {
        guard let selected = state.selectedRowIndex,
              let kind = state.editDraft.rowKind(forGridRow: selected, existingRowCount: state.rows.count)
        else { return }
        switch kind {
        case let .existing(rowIdx):
            toggleDeleteRow(rowIdx)
        case let .inserted(insIdx):
            removeInsertedRow(at: insIdx)
        }
    }

    func discardAllDrafts(state: TableTabDocumentState) {
        previewRefreshTask?.cancel()
        controller.tabRegistry.updateTableTab(id: tabId) { tab in
            tab.editDraft.clearAll()
            tab.isChangePreviewDrawerOpen = false
            tab.changePreviewPlan = nil
            tab.changePreviewError = nil
            if let sel = tab.selectedRowIndex, sel >= tab.rows.count {
                tab.selectedRowIndex = tab.rows.isEmpty ? nil : tab.rows.count - 1
            }
        }
        if !state.rows.isEmpty {
            focusToken &+= 1
        }
    }

    func toggleSqlPreviewDrawer(state: TableTabDocumentState) {
        guard state.editDraft.hasChanges else { return }
        let nextOpen = !state.isChangePreviewDrawerOpen
        controller.tabRegistry.updateTableTab(id: tabId) { tab in
            tab.isChangePreviewDrawerOpen = nextOpen
        }
        if nextOpen {
            Task { await controller.refreshChangePreview(tabId: tabId) }
        }
    }

    func closeSqlPreviewDrawer() {
        previewRefreshTask?.cancel()
        controller.tabRegistry.updateTableTab(id: tabId) { tab in
            tab.isChangePreviewDrawerOpen = false
        }
        focusToken &+= 1
    }

    func schedulePreviewRefresh() {
        previewRefreshTask?.cancel()
        previewRefreshTask = Task {
            try? await Task.sleep(for: .milliseconds(150))
            guard !Task.isCancelled else { return }
            await controller.refreshChangePreview(tabId: tabId)
        }
    }

    func copyPreviewSql(_ sql: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(sql, forType: .string)
        controller.statusMessage = "已复制预览 SQL 到剪贴板（\(String(sql.count)) 字符）"
    }

    func openPreviewSqlInNewTab(_ sql: String, state: TableTabDocumentState) {
        Task {
            await controller.openNewSqlTab(
                database: state.target.database,
                schema: state.target.schema,
                initialSql: sql
            )
        }
    }

    func submitDraft(state: TableTabDocumentState) {
        guard finishActiveInlineEditorIfSafe() else { return }
        let latestState = tabState ?? state
        guard latestState.editDraft.hasChanges, validateRequiredInsertCells(state: latestState) else { return }
        Task { await controller.submitTableDraft(tabId: tabId) }
    }

    func openReview(state: TableTabDocumentState) {
        guard validateRequiredInsertCells(state: state) else { return }
        Task { await controller.prepareEditReview(tabId: tabId) }
    }

    /// Commits any active non-IME field editor before submitting; returns `false` if IME is composing.
    private func finishActiveInlineEditorIfSafe() -> Bool {
        if let textView = NSApp.keyWindow?.firstResponder as? NSTextView {
            if textView.hasMarkedText() {
                return false
            }
            if textView.isFieldEditor {
                NSApp.keyWindow?.makeFirstResponder(nil)
            }
        }
        return true
    }

    private func validateRequiredInsertCells(state: TableTabDocumentState) -> Bool {
        guard let capability = state.editCapability else { return true }
        let missing = state.editDraft.missingRequiredCells(capability: capability)
        guard let first = missing.first else { return true }
        let targetGridRow = state.rows.count + first.insertedIndex
        let targetOrdinal = Int(first.column.meta.ordinal)
        let colNames = Array(
            Set(missing.filter { $0.insertedIndex == first.insertedIndex }.map(\.column.meta.name))
        ).sorted()
        controller.tabRegistry.updateTableTab(id: tabId) { tab in
            tab.selectedRowIndex = targetGridRow
            tab.selectedColumnIndex = targetOrdinal
            tab.editDraft.highlightedMissingCell = CellDraftKey(
                rowIndex: targetGridRow,
                columnOrdinal: targetOrdinal
            )
        }
        controller.statusMessage =
            "待新增行 +\(first.insertedIndex + 1) 仍有未填写的非空列：\(colNames.joined(separator: "、"))"
        scrollToken &+= 1
        focusToken &+= 1
        return false
    }
}
