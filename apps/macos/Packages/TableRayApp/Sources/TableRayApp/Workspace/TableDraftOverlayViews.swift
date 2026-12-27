import SwiftUI

/// Progressive M3 draft banners and staged insert-row tray rendered inside `PaginatedTableTabView`.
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

struct TableStagedInsertedRowsTray: View {
    let state: TableTabDocumentState
    let onEditInsertedCell: (String, AppColumnEditInfo, AppTypedValue) -> Void
    let onRemoveInsertedRow: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("+ 待新增行（\(state.editDraft.insertedRows.count) 行 · 点击字段编辑）")
                .font(.caption.weight(.semibold))
                .foregroundStyle(SemanticTokens.successAccent)
            ForEach(state.editDraft.insertedRows) { insRow in
                insertedRowLine(insRow)
            }
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
        .background(SemanticTokens.successAccent.opacity(0.08))
    }

    private func insertedRowLine(_ insRow: InsertedRowDraft) -> some View {
        HStack(spacing: 6) {
            Text(verbatim: insRow.clientRowKey)
                .font(.caption2.monospaced())
                .foregroundStyle(SemanticTokens.tertiaryText)
            if let colInfos = state.editCapability?.columns {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(colInfos.filter { !$0.isGenerated }) { colInfo in
                            let val = insRow.cells[colInfo.meta.ordinal] ?? .dbDefault
                            let display = TypedValueFormatter.gridDisplay(for: val).text
                            Button {
                                onEditInsertedCell(insRow.clientRowKey, colInfo, val)
                            } label: {
                                Text(verbatim: "\(colInfo.meta.name)=\(display)")
                                    .font(.caption2.monospaced())
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 2)
                                    .background(
                                        SemanticTokens.controlBackground,
                                        in: RoundedRectangle(cornerRadius: 4)
                                    )
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
            Button {
                onRemoveInsertedRow(insRow.clientRowKey)
            } label: {
                Image(systemName: "xmark.circle.fill")
                    .foregroundStyle(SemanticTokens.tertiaryText)
            }
            .buttonStyle(.plain)
        }
    }
}
