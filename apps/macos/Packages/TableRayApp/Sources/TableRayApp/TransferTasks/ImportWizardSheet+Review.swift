import AppKit
import SwiftUI

/// Step 3 (full-file precheck review & tabular preview) and Step 4 (execution outcome)
/// extracted from `ImportWizardSheet` (`M4-08`).
extension ImportWizardSheet {
    @ViewBuilder
    var step3PrecheckView: some View {
        if isPrechecking {
            AppFormGroupCard(title: "正在执行全文件只读预检") {
                HStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text("正在流式扫描整份 CSV，校验列数、非空约束与类型合法性（零写库）…")
                        .font(.system(size: 12))
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
                .padding(.vertical, 12)
            }
        } else if let report = precheckReport {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
                precheckSummaryCard(report)
                if !report.sampleIssues.isEmpty {
                    precheckIssuesCard(report)
                }
                if !report.previewRows.isEmpty {
                    precheckPreviewTable(report.previewRows)
                }
                if safetyProfile == .protected, report.canProceed {
                    protectedConfirmRow
                }
            }
        } else {
            AppInlineCallout(
                "尚未执行预检，请点击右下角「重新预检」验证 CSV 数据质量。",
                systemImage: "info.circle.fill",
                color: SemanticTokens.environmentDev
            )
        }
    }

    private func precheckSummaryCard(_ report: AppImportPrecheckReport) -> some View {
        AppFormGroupCard(
            title: "预检摘要",
            trailing: {
                Button("重新预检", action: runPrecheckAndAdvance)
                    .controlSize(.small)
                    .disabled(isPrechecking)
            },
            content: {
                HStack(spacing: 14) {
                    Image(systemName: report.canProceed ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                        .font(.system(size: 16))
                        .foregroundStyle(report.canProceed ? SemanticTokens.successAccent : SemanticTokens.dangerAccent)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(report.canProceed ? "全文件预检通过，可以安全启动分批导入" : "预检发现数据或映射问题，已阻止写入")
                            .font(.system(size: 12.5, weight: .semibold))
                        Text("总数据行 \(report.totalDataRows) · 通过 \(report.validRows) · 问题 \(report.issueCount)")
                            .font(.system(size: 11.5).monospacedDigit())
                            .foregroundStyle(SemanticTokens.secondaryText)
                    }
                    Spacer()
                }
            }
        )
    }

    private func precheckIssuesCard(_ report: AppImportPrecheckReport) -> some View {
        AppFormGroupCard(
            title: "问题明细",
            subtitle: "展示前 \(report.sampleIssues.count) 条（共 \(report.issueCount) 处）"
        ) {
            ScrollView {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(report.sampleIssues) { issue in
                        Text("行 \(issue.csvLineNumber) [\(issue.kind.rawValue)] \(issue.message)")
                            .font(.system(size: 11.5, design: .monospaced))
                            .foregroundStyle(SemanticTokens.dangerAccent)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
            .frame(maxHeight: 120)
        }
    }

    private func precheckPreviewTable(_ rows: [[AppTypedValue]]) -> some View {
        let headers = activeMappings.map(\.targetColumnName)
        return AppFormGroupCard(
            title: "前 \(rows.count) 行解析预览",
            subtitle: "等宽对齐展示，显式区分 NULL 与空串 \"\""
        ) {
            ScrollView([.horizontal, .vertical]) {
                VStack(alignment: .leading, spacing: 0) {
                    HStack(spacing: 0) {
                        Text("#")
                            .frame(width: 34, alignment: .trailing)
                            .padding(.trailing, 8)
                        ForEach(Array(headers.enumerated()), id: \.offset) { _, colName in
                            Text(verbatim: colName)
                                .frame(width: 120, alignment: .leading)
                                .padding(.horizontal, 6)
                        }
                    }
                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .padding(.vertical, 5)
                    .background(SemanticTokens.subtleSurface)

                    Divider()

                    ForEach(Array(rows.enumerated()), id: \.offset) { idx, row in
                        HStack(spacing: 0) {
                            Text("\(idx + 1)")
                                .foregroundStyle(SemanticTokens.tertiaryText)
                                .frame(width: 34, alignment: .trailing)
                                .padding(.trailing, 8)
                            ForEach(Array(row.enumerated()), id: \.offset) { _, val in
                                previewCellView(val)
                                    .frame(width: 120, alignment: .leading)
                                    .padding(.horizontal, 6)
                            }
                        }
                        .font(.system(size: 11.5, design: .monospaced))
                        .padding(.vertical, 4)
                        .background(idx.isMultiple(of: 2) ? Color.clear : SemanticTokens.subtleSurface.opacity(0.45))
                    }
                }
            }
            .frame(maxHeight: 165)
            .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 6))
            .overlay(
                RoundedRectangle(cornerRadius: 6)
                    .strokeBorder(SemanticTokens.separator.opacity(0.7), lineWidth: 0.75)
            )
        }
    }

    private func previewCellView(_ value: AppTypedValue) -> some View {
        let formatted = Self.formatPreviewValue(value)
        return Text(verbatim: formatted)
            .lineLimit(1)
            .truncationMode(.tail)
            .foregroundStyle(
                value == .null || value == .emptyString
                    ? SemanticTokens.tertiaryText
                    : SemanticTokens.primaryText
            )
    }

    @ViewBuilder
    var step4OutcomeView: some View {
        if isImporting {
            AppFormGroupCard(title: "正在执行分批导入") {
                HStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("正在向「\(environmentTag.name)」分批写入，每批独立短事务提交…")
                            .font(.system(size: 12.5, weight: .medium))
                        Text("遇错将立即回滚当前批并停止后续批次，可在完成后一键导出剩余行 CSV。")
                            .font(.system(size: 11))
                            .foregroundStyle(SemanticTokens.secondaryText)
                    }
                    Spacer()
                    if let onCancelActiveImport {
                        Button("取消导入", role: .destructive, action: onCancelActiveImport)
                            .controlSize(.small)
                    }
                }
                .padding(.vertical, 10)
            }
        } else if let outcome = importOutcome {
            outcomeCard(outcome)
        } else {
            AppInlineCallout(
                "尚未产生执行结果，请返回预检步骤确认后发起导入。",
                systemImage: "info.circle.fill",
                color: SemanticTokens.secondaryText
            )
        }
    }

    private func outcomeCard(_ outcome: AppImportOutcome) -> some View {
        AppFormGroupCard(title: "导入执行回执") {
            switch outcome {
            case let .succeeded(_, _, batches, rows):
                AppInlineCallout(
                    "导入完成：共提交 \(batches) 批 / \(rows) 行，全部生效。",
                    systemImage: "checkmark.circle.fill",
                    color: SemanticTokens.successAccent
                )
            case let .failedPartial(
                task, _, batches, rows, failedBatch, startLine, endLine, remaining, _, errMsg
            ):
                AppInlineCallout(
                    "第 \(failedBatch) 批（CSV 行 \(startLine)–\(endLine)）失败已回滚并停续导入。",
                    systemImage: "xmark.octagon.fill",
                    color: SemanticTokens.dangerAccent
                )
                Text("已提交生效：\(batches) 批（\(rows) 行）· 失败与未读剩余：\(remaining) 行")
                    .font(.system(size: 12, weight: .medium))
                Text("服务端错误：\(errMsg)")
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(SemanticTokens.secondaryText)
                Button("导出失败批与未导入剩余行 CSV…") {
                    exportRemaining(taskId: task.taskId)
                }
                .buttonStyle(.borderedProminent)
            case let .cancelled(task, _, batches, rows, remaining, _):
                AppInlineCallout(
                    "导入已取消：已提交 \(batches) 批（\(rows) 行），剩余 \(remaining) 行未导入。",
                    systemImage: "stop.circle.fill",
                    color: SemanticTokens.warningAccent
                )
                Button("导出未导入剩余行 CSV…") {
                    exportRemaining(taskId: task.taskId)
                }
            case let .pendingVerification(_, verif, batches, rows, uncertainBatch):
                AppInlineCallout(
                    "第 \(uncertainBatch) 批提交前断线，已生成对象级待核实项（\(verif.verificationId)）。",
                    systemImage: "exclamationmark.shield.fill",
                    color: SemanticTokens.dangerAccent
                )
                Text("此前已确认提交 \(batches) 批（\(rows) 行）。请先在任务中心完成核验，绝不自动重试。")
                    .font(.system(size: 12))
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
        }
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
