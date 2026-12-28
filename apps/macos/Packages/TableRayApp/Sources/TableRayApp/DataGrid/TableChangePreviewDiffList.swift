import SwiftUI

/// Structured diff list tab inside `TableChangePreviewDrawer` with two-way grid navigation
/// and per-item revert (`docs/row-commit-transaction-ux-design.md §3.3`).
struct TableChangePreviewDiffList: View {
    let state: TableTabDocumentState
    let onLocateGridRow: (Int, Int?) -> Void
    let onRevertUpdatedCell: (Int, Int) -> Void
    let onToggleDeleteRow: (Int) -> Void
    let onRemoveInsertedRow: (Int) -> Void

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 6) {
                ForEach(Array(state.editDraft.insertedRows.enumerated()), id: \.element.clientRowKey) { idx, draft in
                    insertedDiffRow(index: idx, draft: draft)
                }

                let updatedRows = Set(state.editDraft.updatedCells.keys.map(\.rowIndex))
                    .subtracting(state.editDraft.deletedRowIndices)
                    .sorted()
                ForEach(updatedRows, id: \.self) { rowIdx in
                    updatedDiffRow(rowIndex: rowIdx)
                }

                ForEach(state.editDraft.deletedRowIndices.sorted(), id: \.self) { rowIdx in
                    deletedDiffRow(rowIndex: rowIdx)
                }
            }
            .padding(SemanticTokens.spacingSM)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func insertedDiffRow(index: Int, draft: InsertedRowDraft) -> some View {
        let gridRow = state.rows.count + index
        let summary = state.columns.compactMap { col -> String? in
            guard let val = draft.cells[col.ordinal] else { return "\(col.name)=必填" }
            if case .dbDefault = val { return nil }
            return "\(col.name)=\(TypedValueFormatter.gridDisplay(for: val).text)"
        }.joined(separator: " · ")

        return HStack(spacing: 8) {
            Text("+\(index + 1)")
                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                .foregroundStyle(SemanticTokens.successAccent)
                .frame(width: 32, alignment: .leading)
            Text(verbatim: summary.isEmpty ? "全部使用数据库默认值 (DEFAULT)" : summary)
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
                .lineLimit(2)
            Spacer()
            Button("定位") { onLocateGridRow(gridRow, nil) }
                .controlSize(.mini)
            Button("移除", role: .destructive) { onRemoveInsertedRow(index) }
                .controlSize(.mini)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .background(SemanticTokens.successAccent.opacity(0.08), in: RoundedRectangle(cornerRadius: 5))
    }

    private func updatedDiffRow(rowIndex: Int) -> some View {
        let cellKeys = state.editDraft.updatedCells.keys
            .filter { $0.rowIndex == rowIndex }
            .sorted { $0.columnOrdinal < $1.columnOrdinal }
        return VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                Text("• #\(rowIndex + 1)")
                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                    .foregroundStyle(SemanticTokens.environmentDev)
                Text(verbatim: pkSummary(forExistingRow: rowIndex))
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(SemanticTokens.secondaryText)
                Spacer()
                Button("定位") { onLocateGridRow(rowIndex, cellKeys.first?.columnOrdinal) }
                    .controlSize(.mini)
            }
            ForEach(cellKeys, id: \.self) { key in
                updatedCellRow(rowIndex: rowIndex, key: key)
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 5))
    }

    private func updatedCellRow(rowIndex: Int, key: CellDraftKey) -> some View {
        let colName = state.columns.first(where: { Int($0.ordinal) == key.columnOrdinal })?.name
            ?? "col_\(key.columnOrdinal)"
        let hasOriginal = rowIndex < state.rows.count && key.columnOrdinal < state.rows[rowIndex].values.count
        let origVal: AppTypedValue = hasOriginal ? state.rows[rowIndex].values[key.columnOrdinal] : .null
        let newVal = state.editDraft.updatedCells[key] ?? origVal
        return HStack(spacing: 6) {
            Text(verbatim: colName)
                .font(.system(size: 11, weight: .semibold, design: .monospaced))
            Text(verbatim: TypedValueFormatter.gridDisplay(for: origVal).text)
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(SemanticTokens.tertiaryText)
                .lineLimit(1)
            Text("→")
                .font(.caption2)
                .foregroundStyle(SemanticTokens.secondaryText)
            Text(verbatim: TypedValueFormatter.gridDisplay(for: newVal).text)
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
                .lineLimit(1)
            Spacer()
            Button("撤销") { onRevertUpdatedCell(rowIndex, key.columnOrdinal) }
                .controlSize(.mini)
        }
    }

    private func deletedDiffRow(rowIndex: Int) -> some View {
        HStack(spacing: 8) {
            Text("− #\(rowIndex + 1)")
                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                .foregroundStyle(SemanticTokens.dangerAccent)
            Text(verbatim: "删除行（\(pkSummary(forExistingRow: rowIndex))）")
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
            Spacer()
            Button("定位") { onLocateGridRow(rowIndex, nil) }
                .controlSize(.mini)
            Button("取消删除") { onToggleDeleteRow(rowIndex) }
                .controlSize(.mini)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .background(SemanticTokens.dangerAccent.opacity(0.08), in: RoundedRectangle(cornerRadius: 5))
    }

    private func pkSummary(forExistingRow rowIndex: Int) -> String {
        guard rowIndex >= 0, rowIndex < state.rows.count else { return "行 #\(rowIndex + 1)" }
        let row = state.rows[rowIndex]
        let parts = state.pkColumns.compactMap { pkName -> String? in
            guard let col = state.columns.first(where: { $0.name == pkName }),
                  Int(col.ordinal) < row.values.count
            else { return nil }
            return "\(pkName)=\(TypedValueFormatter.exactRawString(for: row.values[Int(col.ordinal)]))"
        }
        return parts.isEmpty ? "行 #\(rowIndex + 1)" : parts.joined(separator: ", ")
    }
}
