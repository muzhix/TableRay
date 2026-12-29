import SwiftUI

/// Three-part fail-fast execution report view for multi-statement `ScriptRun` (`blueprint.md §5.2`, `M4-09`).
/// Explicitly distinguishes executed (potentially committed), failed (clickable line/col), and skipped statements.
public struct ScriptRunReportView: View {
    public let report: AppScriptRunReport
    public let onJumpToLocation: (UInt32, UInt32) -> Void

    @State private var showExecuted = true
    @State private var showSkipped = true

    public init(
        report: AppScriptRunReport,
        onJumpToLocation: @escaping (UInt32, UInt32) -> Void
    ) {
        self.report = report
        self.onJumpToLocation = onJumpToLocation
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
                summaryBanner
                if let failed = report.failed {
                    failedSection(failed)
                }
                if !report.executed.isEmpty {
                    executedSection
                }
                if !report.skipped.isEmpty {
                    skippedSection
                }
            }
            .padding(12)
        }
        .background(SemanticTokens.windowBackground)
    }

    private var summaryBanner: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: statusSymbol)
                .foregroundStyle(statusColor)
            Text(summaryHeadline)
                .font(.subheadline.weight(.medium))
            Spacer()
            Text("逐条执行 · 遇错即停 · 无隐式事务 · \(report.totalDurationMs) ms")
                .font(.caption)
                .foregroundStyle(SemanticTokens.tertiaryText)
        }
        .padding(10)
        .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 6))
    }

    private var statusSymbol: String {
        if report.unknownAfterDisconnect { return "exclamationmark.shield.fill" }
        if report.failed != nil { return "xmark.octagon.fill" }
        if report.cancelled { return "stop.circle.fill" }
        return "checkmark.circle.fill"
    }

    private var statusColor: Color {
        if report.unknownAfterDisconnect || report.failed != nil { return SemanticTokens.dangerAccent }
        if report.cancelled { return SemanticTokens.warningAccent }
        return SemanticTokens.successAccent
    }

    private var summaryHeadline: String {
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

    private func failedSection(_ failed: AppScriptFailedStatement) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Label(
                    "失败语句 · 第 \(failed.index) 条（行 \(failed.startLine) 列 \(failed.startCol)）",
                    systemImage: "exclamationmark.triangle.fill"
                )
                .font(.caption.weight(.semibold))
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
            Text(failed.errorMessage)
                .font(.caption)
                .foregroundStyle(SemanticTokens.dangerAccent)
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.dangerAccent.opacity(0.08), in: RoundedRectangle(cornerRadius: 6))
    }

    private var executedSection: some View {
        DisclosureGroup(
            "第一段 · 已执行（可能已生效）：\(report.executed.count) 条",
            isExpanded: $showExecuted
        ) {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(report.executed) { item in
                    HStack(spacing: 8) {
                        Text("#\(item.index)")
                            .font(.caption2.monospaced())
                            .foregroundStyle(SemanticTokens.successAccent)
                            .frame(width: 28, alignment: .trailing)
                        Text(item.sqlPreview)
                            .font(.caption.monospaced())
                            .lineLimit(1)
                        Spacer()
                        if let affected = item.affectedRows {
                            Text("影响 \(affected) 行")
                                .font(.caption2)
                                .foregroundStyle(SemanticTokens.secondaryText)
                        }
                        Text("\(item.durationMs) ms")
                            .font(.caption2.monospaced())
                            .foregroundStyle(SemanticTokens.tertiaryText)
                    }
                }
            }
            .padding(.top, 4)
        }
        .font(.caption.weight(.medium))
        .padding(10)
        .background(SemanticTokens.subtleSurface.opacity(0.6), in: RoundedRectangle(cornerRadius: 6))
    }

    private var skippedSection: some View {
        DisclosureGroup(
            "第三段 · 未执行语句：\(report.skipped.count) 条",
            isExpanded: $showSkipped
        ) {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(report.skipped) { item in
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
                }
            }
            .padding(.top, 4)
        }
        .font(.caption.weight(.medium))
        .padding(10)
        .background(SemanticTokens.subtleSurface.opacity(0.4), in: RoundedRectangle(cornerRadius: 6))
    }
}
