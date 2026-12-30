import AppKit
import Foundation

/// Single-window `NSWindowDelegate` presenting one unified close-guard summary sheet (`M4-09`).
@MainActor
final class WorkspaceWindowCloseDelegate: NSObject, NSWindowDelegate {
    private let instanceId: UUID
    private weak var runtime: AppRuntime?

    init(instanceId: UUID, runtime: AppRuntime) {
        self.instanceId = instanceId
        self.runtime = runtime
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        guard let runtime, let entry = runtime.workspaceEntry(for: instanceId) else {
            return true
        }
        if entry.bypassCloseGuardOnce {
            return true
        }
        let summary = WindowCloseGuardSummary.evaluate(
            tabs: entry.controller.tabRegistry.tabs,
            runningTasks: entry.controller.taskJobs
        )
        guard summary.requiresBlockingDecision else {
            return true
        }

        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "窗口「\(entry.controller.profile.name)」存在未提交内容或活动事务"
        alert.informativeText = summary.detailLines.joined(separator: "\n")
        alert.addButton(withTitle: "取消关闭")
        let confirmBtn = alert.addButton(withTitle: summary.primaryConfirmActionTitle)
        confirmBtn.hasDestructiveAction = true

        alert.beginSheetModal(for: sender) { response in
            guard response == .alertSecondButtonReturn else { return }
            Task { @MainActor in
                entry.bypassCloseGuardOnce = true
                await runtime.teardownWorkspaceSafely(entry.controller)
                sender.close()
            }
        }
        return false
    }
}
