import SwiftUI

/// Progressive M3 draft banners rendered inside `PaginatedTableTabView`.
/// Staged insert rows now render natively inside the main data grid (`docs/inline-insert-row-design.md`).
struct TableCommittedReadbackFailedBanner: View {
    let detail: String
    let onRetryRefresh: () -> Void

    var body: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "checkmark.circle.trianglebadge.exclamationmark")
                .foregroundStyle(SemanticTokens.warningAccent)
            Text(detail)
                .font(.caption.weight(.medium))
            Spacer()
            Button("重试只读刷新", action: onRetryRefresh)
                .controlSize(.small)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
        .background(SemanticTokens.warningAccent.opacity(0.12))
    }
}

struct TableStagedEditDraftBanner: View {
    let state: TableTabDocumentState
    let onAppendInsertRow: () -> Void
    let onLocateInsertedRow: (() -> Void)?
    let onUndo: () -> Void
    let onDiscardAll: () -> Void
    let onOpenReview: () -> Void

    var body: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "pencil.circle.fill")
                .foregroundStyle(SemanticTokens.environmentDev)
            Text(state.editDraft.summaryText)
                .font(.caption.weight(.semibold))
            Spacer()
            if !state.editDraft.insertedRows.isEmpty, let onLocateInsertedRow {
                Button("定位新行", action: onLocateInsertedRow)
                    .controlSize(.small)
            }
            if state.editCapability?.editable == true {
                Button("+ 新增行", action: onAppendInsertRow)
                    .controlSize(.small)
            }
            Button("撤销 (⌘Z)", action: onUndo)
                .controlSize(.small)
                .disabled(!state.editDraft.canUndo)
            Button("放弃全部", role: .destructive, action: onDiscardAll)
                .controlSize(.small)
            Button("审查变更 (⌘⇧P)", action: onOpenReview)
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
        .background(SemanticTokens.environmentDev.opacity(0.10))
    }
}
