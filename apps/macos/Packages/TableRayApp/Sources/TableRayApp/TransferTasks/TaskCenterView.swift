import SwiftUI

/// Unified Task Center sheet showing pinned `VerificationItem`s at top, active running tasks
/// with cancel controls, and historical `TaskJob`s with expandable `ExecutionReceipt` timelines (`blueprint.md §8`).
public struct TaskCenterView: View {
    public let openVerifications: [AppVerificationItem]
    public let tasks: [AppTaskJobRecord]
    public let receiptsByTaskId: [String: [AppExecutionReceiptRecord]]
    public let onRefresh: () -> Void
    public let onInspectVerification: (AppVerificationItem) -> Void
    public let onCancelTask: (String) -> Void
    public let onLoadReceipts: (String) -> Void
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
        onClose: @escaping () -> Void
    ) {
        self.openVerifications = openVerifications
        self.tasks = tasks
        self.receiptsByTaskId = receiptsByTaskId
        self.onRefresh = onRefresh
        self.onInspectVerification = onInspectVerification
        self.onCancelTask = onCancelTask
        self.onLoadReceipts = onLoadReceipts
        self.onClose = onClose
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("任务中心与待核实项")
                        .font(.headline)
                    Text("集中追踪受控写入、流式导出、分步执行回执与待核实门控（重启后自动保留未决项，绝不自动重放）")
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
                Spacer()
                Button("刷新", action: onRefresh)
                    .controlSize(.small)
                Button("关闭", role: .cancel, action: onClose)
                    .keyboardShortcut(.cancelAction)
                    .controlSize(.small)
            }

            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
                    if !openVerifications.isEmpty {
                        verificationsSection
                    }
                    tasksSection
                }
            }
            .frame(maxHeight: .infinity)
        }
        .padding(SemanticTokens.spacingLG)
        .frame(width: 700, height: 520)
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
        let metrics = "\(job.progress.phaseLabel) · 已处理 \(job.progress.rowsProcessed) 行 · \(job.progress.elapsedMs) ms"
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
                if job.status == .running, job.taskKind == .export {
                    Button("取消", role: .destructive) { onCancelTask(job.taskId) }
                        .controlSize(.small)
                }
                Button(isExpanded ? "收起回执" : "查看回执") {
                    toggleReceipts(for: job.taskId, isExpanded: isExpanded)
                }
                .controlSize(.small)
            }
            if isExpanded {
                receiptListSection(for: job.taskId)
            }
        }
        .padding(SemanticTokens.spacingSM)
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 8))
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
                        Text("建议：\(guide)")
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
        case .running: SemanticTokens.environmentDev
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
