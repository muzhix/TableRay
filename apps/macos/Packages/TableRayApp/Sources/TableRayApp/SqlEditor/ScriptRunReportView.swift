import SwiftUI

/// Three-part fail-fast execution report view for multi-statement `ScriptRun` (`blueprint.md §5.2`, `M4-09`).
/// Strictly orders sections as ① 已执行 → ② 失败语句 → ③ 未执行, surfaces PG `InTransactionAborted`
/// with one-click rollback, and provides direct jump to verification probe on unknown disconnect.
public struct ScriptRunReportView: View {
    public let report: AppScriptRunReport
    public let onJumpToLocation: (UInt32, UInt32) -> Void
    public let onRollbackTransaction: (() -> Void)?
    public let onInspectVerification: ((String) -> Void)?

    @State private var showExecuted = true
    @State private var showSkipped = true

    public init(
        report: AppScriptRunReport,
        onJumpToLocation: @escaping (UInt32, UInt32) -> Void,
        onRollbackTransaction: (() -> Void)? = nil,
        onInspectVerification: ((String) -> Void)? = nil
    ) {
        self.report = report
        self.onJumpToLocation = onJumpToLocation
        self.onRollbackTransaction = onRollbackTransaction
        self.onInspectVerification = onInspectVerification
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
                summaryBanner
                if report.finalTransactionState == .inTransactionAborted {
                    abortedTransactionBanner
                }
                if report.unknownAfterDisconnect, let vid = report.verificationId {
                    disconnectVerificationBanner(vid)
                }
                if !report.executed.isEmpty {
                    executedSection
                }
                if let failed = report.failed {
                    failedSection(failed)
                }
                if !report.skipped.isEmpty {
                    skippedSection
                }
            }
            .padding(12)
        }
        .background(SemanticTokens.windowBackground)
    }
}

private extension ScriptRunReportView {
    var summaryBanner: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: statusSymbol)
                .foregroundStyle(statusColor)
            Text(summaryHeadline)
                .font(.system(size: 12.5, weight: .semibold))
            Spacer()
            if let failed = report.failed {
                Button("定位失败行 \(failed.startLine)") {
                    onJumpToLocation(failed.startLine, failed.startCol)
                }
                .controlSize(.small)
            }
            Text("逐条执行 · 遇错即停 · 无隐式事务 · \(report.totalDurationMs) ms")
                .font(.system(size: 11).monospacedDigit())
                .foregroundStyle(SemanticTokens.tertiaryText)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.separator.opacity(0.6), lineWidth: 0.75)
        )
    }

    var abortedTransactionBanner: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "exclamationmark.octagon.fill")
                .foregroundStyle(SemanticTokens.dangerAccent)
            Text("当前查询会话事务已中止（需先回滚才能继续执行）")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(SemanticTokens.dangerAccent)
            Spacer()
            if let onRollbackTransaction {
                Button("一键回滚事务", action: onRollbackTransaction)
                    .buttonStyle(.borderedProminent)
                    .tint(SemanticTokens.dangerAccent)
                    .controlSize(.small)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(SemanticTokens.dangerAccent.opacity(0.10), in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.dangerAccent.opacity(0.35), lineWidth: 0.75)
        )
    }

    func disconnectVerificationBanner(_ verificationId: String) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "exclamationmark.shield.fill")
                .foregroundStyle(SemanticTokens.dangerAccent)
            Text("断线时在途语句结果未知，已生成库级待核实项（\(verificationId)），绝不自动重放。")
                .font(.system(size: 12, weight: .medium))
            Spacer()
            if let onInspectVerification {
                Button("一键核验 / 消警") {
                    onInspectVerification(verificationId)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(SemanticTokens.warningAccent.opacity(0.12), in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.warningAccent.opacity(0.35), lineWidth: 0.75)
        )
    }

    var statusSymbol: String {
        if report.unknownAfterDisconnect { return "exclamationmark.shield.fill" }
        if report.failed != nil { return "xmark.octagon.fill" }
        if report.cancelled { return "stop.circle.fill" }
        return "checkmark.circle.fill"
    }

    var statusColor: Color {
        if report.unknownAfterDisconnect || report.failed != nil { return SemanticTokens.dangerAccent }
        if report.cancelled { return SemanticTokens.warningAccent }
        return SemanticTokens.successAccent
    }

    var summaryHeadline: String {
        if report.unknownAfterDisconnect {
            let vid = report.verificationId ?? "待核实"
            return "脚本执行断线状态未知（\(vid)）：已执行 \(report.executed.count) 条，未执行 \(report.skipped.count) 条"
        }
        if let failed = report.failed {
            return "第 \(failed.index)/\(report.totalStatements) 条语句失败："
                + "已执行 \(report.executed.count) 条，未执行 \(report.skipped.count) 条"
        }
        if report.cancelled {
            return "脚本已取消：已执行 \(report.executed.count) 条，未执行 \(report.skipped.count) 条"
        }
        return "脚本执行完成：共 \(report.totalStatements) 条语句全部成功"
    }

    var executedSection: some View {
        DisclosureGroup(
            "第一段 · 已执行（可能已生效）：\(report.executed.count) 条",
            isExpanded: $showExecuted
        ) {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(report.executed) { item in
                    Button {
                        onJumpToLocation(item.startLine, item.startCol)
                    } label: {
                        HStack(spacing: 8) {
                            Text("#\(item.index)")
                                .font(.caption2.monospaced())
                                .foregroundStyle(SemanticTokens.successAccent)
                                .frame(width: 28, alignment: .trailing)
                            Text(item.sqlPreview)
                                .font(.caption.monospaced())
                                .foregroundStyle(SemanticTokens.primaryText)
                                .lineLimit(1)
                            Spacer()
                            if let rows = item.resultRowCount, rows > 0 {
                                Text("返回 \(rows) 行")
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(SemanticTokens.secondaryText)
                            }
                            if let affected = item.affectedRows {
                                Text("影响 \(affected) 行")
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(SemanticTokens.secondaryText)
                            }
                            Text("行 \(item.startLine) · \(item.durationMs) ms")
                                .font(.caption2.monospaced())
                                .foregroundStyle(SemanticTokens.tertiaryText)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.top, 6)
        }
        .font(.system(size: 12, weight: .semibold))
        .padding(10)
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.separator.opacity(0.6), lineWidth: 0.75)
        )
    }

    func failedSection(_ failed: AppScriptFailedStatement) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Label(
                    "第二段 · 失败语句：第 \(failed.index) 条（行 \(failed.startLine) 列 \(failed.startCol)）",
                    systemImage: "exclamationmark.triangle.fill"
                )
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(SemanticTokens.dangerAccent)
                Spacer()
                Button("定位到行 \(failed.startLine)") {
                    onJumpToLocation(failed.startLine, failed.startCol)
                }
                .controlSize(.small)
            }
            Text(failed.sqlPreview)
                .font(.caption.monospaced())
                .foregroundStyle(SemanticTokens.primaryText)
                .textSelection(.enabled)
            Text(failed.errorMessage)
                .font(.caption)
                .foregroundStyle(SemanticTokens.dangerAccent)
                .textSelection(.enabled)
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.dangerAccent.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.dangerAccent.opacity(0.32), lineWidth: 0.75)
        )
    }

    var skippedSection: some View {
        DisclosureGroup(
            "第三段 · 未执行语句：\(report.skipped.count) 条",
            isExpanded: $showSkipped
        ) {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(report.skipped) { item in
                    Button {
                        onJumpToLocation(item.startLine, item.startCol)
                    } label: {
                        HStack(spacing: 8) {
                            Text("#\(item.index)")
                                .font(.caption2.monospaced())
                                .foregroundStyle(SemanticTokens.tertiaryText)
                                .frame(width: 28, alignment: .trailing)
                            Text(item.sqlPreview)
                                .font(.caption.monospaced())
                                .foregroundStyle(SemanticTokens.secondaryText)
                                .lineLimit(1)
                            Spacer()
                            Text("行 \(item.startLine)")
                                .font(.caption2.monospaced())
                                .foregroundStyle(SemanticTokens.tertiaryText)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.top, 6)
        }
        .font(.system(size: 12, weight: .semibold))
        .padding(10)
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.separator.opacity(0.6), lineWidth: 0.75)
        )
    }
}
