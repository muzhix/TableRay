import AppKit
import Foundation

/// Single-window `NSWindowDelegate` proxy presenting one unified close-guard summary sheet (`M4-09`)
/// while forwarding all native SwiftUI `AppKitWindowDelegate` callbacks (including `windowWillClose`)
/// so closed workspace windows tear down cleanly, unregister from `AppRuntime`, and release all DB sessions.
@MainActor
final class WorkspaceWindowCloseDelegate: NSObject, NSWindowDelegate {
    private let instanceId: UUID
    private weak var runtime: AppRuntime?
    nonisolated(unsafe) weak var forwardedDelegate: (any NSWindowDelegate)?

    init(
        instanceId: UUID,
        runtime: AppRuntime,
        forwardedDelegate: (any NSWindowDelegate)? = nil
    ) {
        self.instanceId = instanceId
        self.runtime = runtime
        self.forwardedDelegate = forwardedDelegate
        super.init()
    }

    override nonisolated func responds(to aSelector: Selector!) -> Bool {
        if super.responds(to: aSelector) {
            return true
        }
        return forwardedDelegate?.responds(to: aSelector) ?? false
    }

    override nonisolated func forwardingTarget(for aSelector: Selector!) -> Any? {
        if let forwarded = forwardedDelegate, forwarded.responds(to: aSelector) {
            return forwarded
        }
        return super.forwardingTarget(for: aSelector)
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        guard let runtime, let entry = runtime.workspaceEntry(for: instanceId) else {
            return forwardedDelegate?.windowShouldClose?(sender) ?? true
        }
        if entry.bypassCloseGuardOnce {
            return forwardedDelegate?.windowShouldClose?(sender) ?? true
        }
        let summary = WindowCloseGuardSummary.evaluate(
            tabs: entry.controller.tabRegistry.tabs,
            runningTasks: entry.controller.taskJobs
        )
        guard summary.requiresBlockingDecision else {
            return forwardedDelegate?.windowShouldClose?(sender) ?? true
        }

        if sender.isMiniaturized {
            sender.deminiaturize(nil)
        }
        sender.makeKeyAndOrderFront(nil)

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

    func windowWillClose(_ notification: Notification) {
        let originalDelegate = forwardedDelegate
        runtime?.handleWorkspaceWindowWillClose(instanceId: instanceId)
        if let window = notification.object as? NSWindow, window.delegate === self {
            window.delegate = originalDelegate
        }
        originalDelegate?.windowWillClose?(notification)
    }
}
