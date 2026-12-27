import SwiftUI

/// Explicit paste mapping preview shown whenever clipboard data exceeds grid bounds or hits
/// read-only / primary-key / binary columns (`blueprint.md §6.2`).
public struct PastePreviewSheet: View {
    public let analysis: PastePreviewAnalysis
    public let onCancel: () -> Void
    public let onConfirm: () -> Void

    public init(
        analysis: PastePreviewAnalysis,
        onCancel: @escaping () -> Void,
        onConfirm: @escaping () -> Void
    ) {
        self.analysis = analysis
        self.onCancel = onCancel
        self.onConfirm = onConfirm
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "doc.on.clipboard")
                    .font(.title2)
                    .foregroundStyle(SemanticTokens.warningAccent)
                VStack(alignment: .leading, spacing: 2) {
                    Text("批量粘贴越界与映射预览")
                        .font(.headline)
                    Text("TableRay 不会自动新增行，也不会静默覆盖越界或只读单元格。")
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
            }

            Divider()

            VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
                summaryRow(
                    symbol: "checkmark.circle.fill",
                    color: SemanticTokens.successAccent,
                    text: "可暂存写入的合法单元格：\(analysis.plannedCells.count) 格"
                )
                if analysis.outOfBoundsRowCount > 0 {
                    summaryRow(
                        symbol: "exclamationmark.triangle.fill",
                        color: SemanticTokens.warningAccent,
                        text: "超出当前页行数的未写入行：\(analysis.outOfBoundsRowCount) 行（已忽略，不自动新增）"
                    )
                }
                if analysis.outOfBoundsColumnCount > 0 {
                    summaryRow(
                        symbol: "exclamationmark.triangle.fill",
                        color: SemanticTokens.warningAccent,
                        text: "超出可见列数的未写入单元格：\(analysis.outOfBoundsColumnCount) 格（已忽略）"
                    )
                }
                if analysis.skippedReadOnlyCount > 0 {
                    summaryRow(
                        symbol: "lock.fill",
                        color: SemanticTokens.secondaryText,
                        text: "已跳过只读/主键/二进制列（\(analysis.skippedReadOnlyCount) 格）："
                            + analysis.skippedReadOnlyColumns.joined(separator: ", ")
                    )
                }
            }
            .padding(SemanticTokens.spacingMD)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 8))

            HStack {
                Spacer()
                Button("取消", role: .cancel, action: onCancel)
                    .keyboardShortcut(.cancelAction)
                Button("仅暂存合法单元格 (\(analysis.plannedCells.count))", action: onConfirm)
                    .buttonStyle(.borderedProminent)
                    .disabled(analysis.plannedCells.isEmpty)
            }
        }
        .padding(SemanticTokens.spacingLG)
        .frame(width: 480)
    }

    private func summaryRow(symbol: String, color: Color, text: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: symbol)
                .foregroundStyle(color)
            Text(text)
                .font(.callout)
        }
    }
}
