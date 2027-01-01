import AppKit
import SwiftUI

/// Unified Task Center sheet showing pinned `VerificationItem`s at top, active running tasks
/// with live polling & cancel controls, and historical `TaskJob`s with Finder reveal and
/// expandable `ExecutionReceipt` timelines (`blueprint.md §8`, `ADR-0013`).
public struct TaskCenterView: View {
    public let openVerifications: [AppVerificationItem]
    public let tasks: [AppTaskJobRecord]
    public let receiptsByTaskId: [String: [AppExecutionReceiptRecord]]
    public let onRefresh: () -> Void
    public let onInspectVerification: (AppVerificationItem) -> Void
    public let onCancelTask: (String) -> Void
    public let onLoadReceipts: (String) -> Void
    public let onOpenSqlFile: ((String) -> Void)?
    public let onClose: () -> Void

    @State private var expandedTaskIds: Set<String> = []

    public init(
        openVerifications: [AppVerificationItem],
        tasks: [AppTaskJobRecord],
        receiptsByTaskId: [String: [AppExecutionReceiptRecord]],
        onRefresh: @escaping () -> Void,
        onInspectVerification: @escaping (AppVerificationItem) -> Void,
        onCancelTask: @escaping (String) -> Void,
        onLoadReceipts: @escaping (String) -> Void,
        onOpenSqlFile: ((String) -> Void)? = nil,
        onClose: @escaping () -> Void
    ) {
        self.openVerifications = openVerifications
        self.tasks = tasks
        self.receiptsByTaskId = receiptsByTaskId
        self.onRefresh = onRefresh
        self.onInspectVerification = onInspectVerification
        self.onCancelTask = onCancelTask
        self.onLoadReceipts = onLoadReceipts
        self.onOpenSqlFile = onOpenSqlFile
        self.onClose = onClose
    }

    private var hasRunningTasks: Bool {
        tasks.contains { $0.status == .running }
    }

    public var body: some View {
        AppModalSheetScaffold(
            title: "任务中心与待核实项",
            subtitle: "集中追踪受控写入、流式导出、CSV 导入、脚本执行回执与待核实门控（重启自动保留未决项，绝不自动重放）",
            systemImage: "list.bullet.rectangle.portrait",
            headerTrailing: {
                HStack(spacing: 8) {
                    if hasRunningTasks {
                        ProgressView()
                            .controlSize(.small)
                    }
                    Button("刷新", action: onRefresh)
                        .controlSize(.small)
                }
            },
            content: {
                if !openVerifications.isEmpty {
                    verificationsSection
                }
                tasksSection
            },
            footerTrailing: {
                Button("关闭", role: .cancel, action: onClose)
                    .keyboardShortcut(.cancelAction)
            }
        )
        .frame(width: 740, height: 540)
        .task(id: hasRunningTasks) {
            guard hasRunningTasks else { return }
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(500))
                guard !Task.isCancelled else { break }
                onRefresh()
            }
        }
    }

    private var verificationsSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(SemanticTokens.dangerAccent)
                Text("未决待核实项（\(openVerifications.count)）")
                    .font(.callout.weight(.semibold))
            }
            ForEach(openVerifications) { item in
                HStack(spacing: SemanticTokens.spacingSM) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(scopeLabel(item.scope))
                            .font(.callout.weight(.medium))
                        Text(verbatim: "\(item.verificationId) · \(item.createdAt)")
                            .font(.caption.monospaced())
                            .foregroundStyle(SemanticTokens.tertiaryText)
                    }
                    Spacer()
                    Button("一键只读核验 / 消警") {
                        onInspectVerification(item)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                }
                .padding(SemanticTokens.spacingSM)
                .background(SemanticTokens.dangerAccent.opacity(0.10), in: RoundedRectangle(cornerRadius: 8))
            }
        }
    }

    private var tasksSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("后台任务与回执（\(tasks.count)）")
                .font(.callout.weight(.semibold))
            if tasks.isEmpty {
                Text("暂无后台任务记录。")
                    .font(.callout)
                    .foregroundStyle(SemanticTokens.tertiaryText)
                    .frame(maxWidth: .infinity, minHeight: 120)
            } else {
                ForEach(tasks) { job in
                    taskCard(job)
                }
            }
        }
    }

    private func taskCard(_ job: AppTaskJobRecord) -> some View {
        let isExpanded = expandedTaskIds.contains(job.taskId)
        let metrics = formatTaskMetrics(job.progress)
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: SemanticTokens.spacingSM) {
                statusBadge(job.status)
                VStack(alignment: .leading, spacing: 2) {
                    Text("\(job.taskKind.displayTitle) · \(job.scopeSummary)")
                        .font(.callout.weight(.medium))
                    Text(metrics)
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
                Spacer()
                let canCancel = job.status == .running && job.taskKind != .rowApply && job.taskKind != .ddlApply
                if canCancel {
                    Button("取消", role: .destructive) { onCancelTask(job.taskId) }
                        .controlSize(.small)
                }
                exportOutputActions(for: job)
                Button(isExpanded ? "收起回执" : "查看回执") {
                    toggleReceipts(for: job.taskId, isExpanded: isExpanded)
                }
                .controlSize(.small)
            }
            if isExpanded {
                receiptListSection(for: job.taskId)
            }
        }
        .padding(10)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 1)
        )
    }

    private func formatTaskMetrics(_ progress: AppTaskProgress) -> String {
        let bytesDesc = progress.bytesWritten > 0
            ? " · \(ByteCountFormatter.string(fromByteCount: Int64(progress.bytesWritten), countStyle: .file))"
            : ""
        return "\(progress.phaseLabel) · 已处理 \(progress.rowsProcessed) 行\(bytesDesc) · \(progress.elapsedMs) ms"
    }

    @ViewBuilder
    private func exportOutputActions(for job: AppTaskJobRecord) -> some View {
        if job.taskKind == .export, job.status == .succeeded, let outputPath = job.progress.outputPath {
            if !outputPath.isEmpty {
                if outputPath.lowercased().hasSuffix(".sql"), let onOpenSqlFile {
                    Button("在 SQL 标签打开") { onOpenSqlFile(outputPath) }
                        .controlSize(.small)
                }
                Button("在 Finder 中显示") { revealInFinder(path: outputPath) }
                    .controlSize(.small)
            }
        }
    }

    private func revealInFinder(path: String) {
        let url = URL(fileURLWithPath: path)
        if FileManager.default.fileExists(atPath: path) {
            NSWorkspace.shared.activateFileViewerSelecting([url])
        } else {
            NSWorkspace.shared.open(url.deletingLastPathComponent())
        }
    }

    private func toggleReceipts(for taskId: String, isExpanded: Bool) {
        if isExpanded {
            expandedTaskIds.remove(taskId)
        } else {
            expandedTaskIds.insert(taskId)
            onLoadReceipts(taskId)
        }
    }

    @ViewBuilder
    private func receiptListSection(for taskId: String) -> some View {
        let receipts = receiptsByTaskId[taskId] ?? []
        if receipts.isEmpty {
            Text("暂无执行回执明细。")
                .font(.caption)
                .foregroundStyle(SemanticTokens.tertiaryText)
        } else {
            ForEach(receipts) { rec in
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: "#\(rec.stepIndex) [\(rec.phase)] \(rec.affectedSummary)")
                        .font(.caption.monospaced())
                    if let guide = rec.verificationGuide, !guide.isEmpty {
                        Text("说明：\(guide)")
                            .font(.caption)
                            .foregroundStyle(SemanticTokens.secondaryText)
                    }
                }
                .padding(6)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(SemanticTokens.windowBackground, in: RoundedRectangle(cornerRadius: 4))
            }
        }
    }

    private func statusBadge(_ status: AppTaskStatus) -> some View {
        let color: Color = switch status {
        case .running: SemanticTokens.interactiveAccent
        case .succeeded: SemanticTokens.successAccent
        case .failed: SemanticTokens.dangerAccent
        case .cancelled: SemanticTokens.secondaryText
        case .pendingVerification: SemanticTokens.warningAccent
        }
        return Text(status.displayTitle)
            .font(.caption.weight(.semibold))
            .foregroundStyle(color)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(color.opacity(0.14), in: Capsule())
    }

    private func scopeLabel(_ scope: AppVerificationScope) -> String {
        switch scope {
        case let .object(target):
            let path = target.schema.map { "\(target.database).\($0).\(target.objectName)" }
                ?? "\(target.database).\(target.objectName)"
            return "对象级硬门控：\(path)（已锁定本表写入）"
        case let .database(_, database):
            return "库级门控：\(database)（新写前需二次知情确认）"
        }
    }
}
