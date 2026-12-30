import AppKit
import Foundation

public extension AppRuntime {
    /// Evaluates aggregated close-blocking hazards across every open workspace window (`⌘Q` guard).
    func evaluateApplicationTermination() -> NSApplication.TerminateReply {
        let summaries = openWorkspaces.values.map { entry in
            WindowCloseGuardSummary.evaluate(
                tabs: entry.controller.tabRegistry.tabs,
                runningTasks: entry.controller.taskJobs
            )
        }
        let combined = WindowCloseGuardSummary.aggregate(summaries)
        guard combined.requiresBlockingDecision else {
            return .terminateNow
        }

        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "确认退出 TableRay？"
        alert.informativeText = combined.detailLines.joined(separator: "\n")
        alert.addButton(withTitle: "取消退出")
        let confirmBtn = alert.addButton(withTitle: combined.primaryConfirmActionTitle)
        confirmBtn.hasDestructiveAction = true

        let response = alert.runModal()
        guard response == .alertSecondButtonReturn else {
            return .terminateCancel
        }

        let entries = Array(openWorkspaces.values)
        Task { @MainActor in
            for entry in entries {
                entry.bypassCloseGuardOnce = true
                await self.teardownWorkspaceSafely(entry.controller)
            }
            NSApplication.shared.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    /// Rolls back all active transactions, cancels running background tasks, and closes sessions cleanly.
    func teardownWorkspaceSafely(_ controller: ConnectedWorkspaceController) async {
        controller.markClosing()
        let activeJobs = controller.taskJobs.filter {
            $0.status == .running && ($0.taskKind == .importData || $0.taskKind == .scriptRun)
        }
        for job in activeJobs {
            _ = controller.engine.cancelTask(taskId: job.taskId)
        }
        for sql in controller.sqlTabs where sql.transactionState.isActiveOrAborted {
            if let sid = sql.sessionId {
                _ = try? await controller.engine.rollbackTx(sessionId: sid)
            }
        }
        await controller.closeAllSessions()
    }

    /// Synchronously unregisters a closing workspace window, tears down its sessions idempotently,
    /// and updates the global menu bar indicator across remaining open windows.
    func handleWorkspaceWindowWillClose(instanceId: UUID) {
        guard let entry = removeWorkspaceEntry(instanceId: instanceId) else {
            refreshGlobalStatusBarActivity()
            return
        }
        entry.window = nil
        entry.closeDelegate = nil
        entry.controller.markClosing()
        refreshGlobalStatusBarActivity()
        restoreConnectionCenterIfAutoHidden()
        Task { @MainActor in
            await self.teardownWorkspaceSafely(entry.controller)
        }
    }

    /// Requests closing a single workspace window through the unified close-guard flow (`windowShouldClose`),
    /// with a safe fallback when the backing `NSWindow` is already gone.
    @discardableResult
    func requestCloseWorkspace(instanceId: UUID) -> Bool {
        guard let entry = openWorkspaces[instanceId] else { return false }
        let summary = WindowCloseGuardSummary.evaluate(
            tabs: entry.controller.tabRegistry.tabs,
            runningTasks: entry.controller.taskJobs
        )
        if let window = entry.window {
            if window.attachedSheet != nil {
                focusWindow(window)
                return false
            }
            if summary.requiresBlockingDecision {
                focusWindow(window)
            }
            window.performClose(nil)
            return true
        }
        if summary.requiresBlockingDecision {
            let alert = NSAlert()
            alert.alertStyle = .warning
            alert.messageText = "窗口「\(entry.controller.profile.name)」存在未提交内容或活动事务"
            alert.informativeText = summary.detailLines.joined(separator: "\n")
            alert.addButton(withTitle: "取消关闭")
            let confirmBtn = alert.addButton(withTitle: summary.primaryConfirmActionTitle)
            confirmBtn.hasDestructiveAction = true
            guard alert.runModal() == .alertSecondButtonReturn else {
                return false
            }
        }
        handleWorkspaceWindowWillClose(instanceId: instanceId)
        return true
    }

    /// Requests closing every open workspace window bound to `connectionId` without affecting other connections.
    @discardableResult
    func requestCloseWorkspaces(forConnectionId connectionId: String) -> Int {
        let matchingIds = openWorkspaces.values
            .filter { $0.connectionId == connectionId }
            .map(\.windowInstanceId)
        var triggeredCount = 0
        for instanceId in matchingIds where requestCloseWorkspace(instanceId: instanceId) {
            triggeredCount += 1
        }
        return triggeredCount
    }

    /// Requests closing the currently focused workspace window (`⌘⇧W`).
    /// Does nothing when the key/main window is the Connection Center or an auxiliary panel.
    @discardableResult
    func requestCloseActiveWorkspaceWindow() -> Bool {
        let candidateWindows = [NSApplication.shared.keyWindow, NSApplication.shared.mainWindow].compactMap(\.self)
        for window in candidateWindows {
            if let entry = openWorkspaces.values.first(where: { $0.window === window }) {
                return requestCloseWorkspace(instanceId: entry.windowInstanceId)
            }
        }
        return false
    }

    /// Recomputes menu bar `Busy` / `Attention` state across all remaining open workspaces.
    func refreshGlobalStatusBarActivity() {
        var anyRunning = false
        var anyAttention = false
        for entry in openWorkspaces.values {
            let controller = entry.controller
            if controller.sqlTabs.contains(where: \.isRunning) || controller.attentionSummary.runningTaskCount > 0 {
                anyRunning = true
            }
            if !controller.openVerifications.isEmpty || controller.attentionSummary.failedAttentionCount > 0 {
                anyAttention = true
            }
        }
        if !anyAttention, let engineClient, let summary = try? engineClient.attentionSummary() {
            anyAttention = summary.openVerificationCount > 0 || summary.failedAttentionCount > 0
            anyRunning = anyRunning || summary.runningTaskCount > 0
        }
        StatusBarController.shared.updateActivity(
            hasRunningWork: anyRunning,
            hasPendingVerification: anyAttention
        )
    }
}
