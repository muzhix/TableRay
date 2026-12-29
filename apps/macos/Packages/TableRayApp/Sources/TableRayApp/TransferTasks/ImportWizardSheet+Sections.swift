import AppKit
import SwiftUI

/// Sub-sections and preview/outcome rendering for `ImportWizardSheet` (`T06` import, `M4-08`).
extension ImportWizardSheet {
    var mappingSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("列映射（共 \(mappings.count) 列）").font(.subheadline.weight(.medium))
            VStack(spacing: 4) {
                ForEach($mappings) { $mapping in
                    HStack {
                        Text("#\(mapping.csvColumnIndex + 1) \(mapping.csvHeaderName)")
                            .font(.caption.monospaced())
                            .frame(width: 220, alignment: .leading)
                        Image(systemName: "arrow.right")
                            .font(.caption2)
                            .foregroundStyle(SemanticTokens.tertiaryText)
                        Picker("目标列", selection: $mapping.targetColumnName) {
                            ForEach(targetColumns, id: \.self) { col in
                                Text(col).tag(col)
                            }
                        }
                        .labelsHidden()
                        .frame(width: 220)
                        Spacer()
                    }
                }
            }
            .padding(10)
            .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 8))
        }
    }

    func precheckReportSection(_ report: AppImportPrecheckReport) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: report.canProceed ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                    .foregroundStyle(report.canProceed ? SemanticTokens.successAccent : SemanticTokens.dangerAccent)
                Text(
                    "总数据行 \(report.totalDataRows) · 通过 \(report.validRows) · 问题 \(report.issueCount)"
                )
                .font(.subheadline.weight(.medium))
            }

            if !report.sampleIssues.isEmpty {
                precheckIssuesList(report.sampleIssues)
            }
            if !report.previewRows.isEmpty {
                precheckPreviewGrid(report.previewRows)
            }
        }
        .padding(10)
        .background(SemanticTokens.subtleSurface.opacity(0.5), in: RoundedRectangle(cornerRadius: 8))
    }

    private func precheckIssuesList(_ issues: [AppImportPrecheckIssue]) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(issues.prefix(12)) { issue in
                Text("行 \(issue.csvLineNumber) [\(issue.kind.rawValue)]: \(issue.message)")
                    .font(.caption.monospaced())
                    .foregroundStyle(SemanticTokens.dangerAccent)
            }
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.dangerAccent.opacity(0.08), in: RoundedRectangle(cornerRadius: 6))
    }

    private func precheckPreviewGrid(_ rows: [[AppTypedValue]]) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("前 \(rows.count) 行解析预览（显式区分 NULL 与 \"\"）")
                .font(.caption)
                .foregroundStyle(SemanticTokens.secondaryText)
            ScrollView(.horizontal) {
                VStack(alignment: .leading, spacing: 3) {
                    ForEach(Array(rows.prefix(6).enumerated()), id: \.offset) { idx, row in
                        HStack(spacing: 8) {
                            Text("#\(idx + 1)")
                                .font(.caption2.monospaced())
                                .foregroundStyle(SemanticTokens.tertiaryText)
                                .frame(width: 28, alignment: .trailing)
                            ForEach(Array(row.enumerated()), id: \.offset) { _, val in
                                Text(Self.formatPreviewValue(val))
                                    .font(.caption.monospaced())
                                    .foregroundStyle(
                                        val == .null ? SemanticTokens.tertiaryText : SemanticTokens.primaryText
                                    )
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 2)
                                    .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 4))
                            }
                        }
                    }
                }
            }
        }
    }

    func outcomeSection(_ outcome: AppImportOutcome) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            switch outcome {
            case let .succeeded(_, _, batches, rows):
                Label("导入完成：共提交 \(batches) 批 / \(rows) 行。", systemImage: "checkmark.circle.fill")
                    .foregroundStyle(SemanticTokens.successAccent)
            case let .failedPartial(
                task, _, batches, rows, failedBatch, startLine, endLine, remaining, _, errMsg
            ):
                Label(
                    "第 \(failedBatch) 批（CSV 行 \(startLine)–\(endLine)）失败已回滚并停续导入。",
                    systemImage: "xmark.octagon.fill"
                )
                .foregroundStyle(SemanticTokens.dangerAccent)
                Text("已提交生效：\(batches) 批（\(rows) 行）· 失败与未读剩余：\(remaining) 行 · 原因：\(errMsg)")
                    .font(.caption)
                Button("导出失败批与未导入剩余行 CSV…") {
                    exportRemaining(taskId: task.taskId)
                }
            case let .cancelled(task, _, batches, rows, remaining, _):
                Label(
                    "已取消：已提交 \(batches) 批（\(rows) 行），剩余 \(remaining) 行未导入。",
                    systemImage: "stop.circle.fill"
                )
                .foregroundStyle(SemanticTokens.warningAccent)
                Button("导出未导入剩余行 CSV…") {
                    exportRemaining(taskId: task.taskId)
                }
            case let .pendingVerification(_, verif, batches, rows, uncertainBatch):
                Label(
                    "第 \(uncertainBatch) 批提交前断线，已生成对象级待核实项（\(verif.verificationId)）。",
                    systemImage: "exclamationmark.shield.fill"
                )
                .foregroundStyle(SemanticTokens.dangerAccent)
                Text("此前已确认提交 \(batches) 批（\(rows) 行）。请先完成核验，绝不自动重试。")
                    .font(.caption)
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 8))
    }

    static func formatPreviewValue(_ value: AppTypedValue) -> String {
        switch value {
        case .null: "NULL"
        case .emptyString: "\"\""
        case .dbDefault: "DEFAULT"
        case let .int64(intVal): String(intVal)
        case let .uint64(uintVal): String(uintVal)
        case let .decimal(raw, _): raw
        case let .text(textVal): textVal
        default: formatRichPreviewValue(value)
        }
    }

    private static func formatRichPreviewValue(_ value: AppTypedValue) -> String {
        switch value {
        case let .temporal(raw, _, _): raw
        case let .blob(_, totalLen): "<BLOB \(totalLen)B>"
        case let .unloaded(byteLen, preview): preview ?? "<\(byteLen)B>"
        case let .unknown(_, dialectType): "<\(dialectType)>"
        default: ""
        }
    }
}
