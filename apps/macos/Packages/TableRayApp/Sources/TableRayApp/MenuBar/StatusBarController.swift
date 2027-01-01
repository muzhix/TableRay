import AppKit
import Foundation

/// User preference controlling when the single application-level menu bar icon is visible (DESIGN.md §7).
public enum MenuBarVisibilityPreference: String, Sendable, CaseIterable {
    case whenMinimized
    case always
    case never
}

/// Pure, unit-testable state machine governing menu bar visibility, priority state, and zero-leakage titles.
public struct MenuBarVisibilityModel: Sendable, Equatable {
    public var preference: MenuBarVisibilityPreference
    public var minimizedWorkspaceWindowIDs: Set<String>
    public var hasPendingVerification: Bool
    public var hasRunningWork: Bool

    public init(
        preference: MenuBarVisibilityPreference = .whenMinimized,
        minimizedWorkspaceWindowIDs: Set<String> = [],
        hasPendingVerification: Bool = false,
        hasRunningWork: Bool = false
    ) {
        self.preference = preference
        self.minimizedWorkspaceWindowIDs = minimizedWorkspaceWindowIDs
        self.hasPendingVerification = hasPendingVerification
        self.hasRunningWork = hasRunningWork
    }

    public var shouldShowStatusItem: Bool {
        switch preference {
        case .whenMinimized:
            !minimizedWorkspaceWindowIDs.isEmpty
        case .always:
            true
        case .never:
            false
        }
    }

    /// Strict three-state priority (`Attention > Busy > Idle`, DESIGN.md §7).
    public var effectiveStatusState: MenuBarStatusState {
        if hasPendingVerification {
            return .attention
        }
        if hasRunningWork {
            return .busy
        }
        return .idle
    }

    /// Strictly sanitized menu titles containing ZERO hosts, databases, tables, SQL, or credentials.
    public func menuItemTitles(workspaceWindowCount: Int) -> [String] {
        var titles = [AppStrings.localized("menubar.show"), "显示连接中心"]
        if workspaceWindowCount > 1 {
            for idx in 1 ... workspaceWindowCount {
                titles.append("工作窗口 \(idx)")
            }
        }
        titles.append(contentsOf: ["任务中心", "设置…", "退出 TableRay"])
        return titles
    }

    public mutating func registerWorkspaceWindowMinimized(_ windowId: String, isWorkspaceWindow: Bool) {
        guard isWorkspaceWindow else { return }
        minimizedWorkspaceWindowIDs.insert(windowId)
    }

    public mutating func registerWorkspaceWindowRestoredOrClosed(_ windowId: String) {
        minimizedWorkspaceWindowIDs.remove(windowId)
    }
}

/// Singleton application-level `NSStatusItem` controller obeying DESIGN.md §7 zero-leakage rules.
@MainActor
public final class StatusBarController: NSObject {
    public static let shared = StatusBarController()

    public var onShowConnectionCenter: (() -> Void)?
    public var onOpenSettings: (() -> Void)?

    private var statusItem: NSStatusItem?
    private var model = MenuBarVisibilityModel()
    private var trackedWorkspaceWindows: [NSWindow] = []

    override private init() {
        super.init()
    }

    public func startObservingWindows() {
        let center = NotificationCenter.default
        center.addObserver(
            self,
            selector: #selector(handleWindowWillMiniaturize(_:)),
            name: NSWindow.willMiniaturizeNotification,
            object: nil
        )
        center.addObserver(
            self,
            selector: #selector(handleWindowDidDeminiaturize(_:)),
            name: NSWindow.didDeminiaturizeNotification,
            object: nil
        )
        center.addObserver(
            self,
            selector: #selector(handleWindowWillClose(_:)),
            name: NSWindow.willCloseNotification,
            object: nil
        )
        refreshStatusItem()
    }

    public func updatePreference(_ preference: MenuBarVisibilityPreference) {
        model.preference = preference
        refreshStatusItem()
    }

    public func updateActivity(hasRunningWork: Bool, hasPendingVerification: Bool) {
        model.hasRunningWork = hasRunningWork
        model.hasPendingVerification = hasPendingVerification
        refreshStatusItem()
    }

    @objc private func handleWindowWillMiniaturize(_ notification: Notification) {
        guard let window = notification.object as? NSWindow else { return }
        let isWorkspace = isTrackableWorkspaceWindow(window)
        if isWorkspace, !trackedWorkspaceWindows.contains(where: { $0 === window }) {
            trackedWorkspaceWindows.append(window)
        }
        model.registerWorkspaceWindowMinimized(windowIdentifier(window), isWorkspaceWindow: isWorkspace)
        refreshStatusItem()
    }

    @objc private func handleWindowDidDeminiaturize(_ notification: Notification) {
        guard let window = notification.object as? NSWindow else { return }
        model.registerWorkspaceWindowRestoredOrClosed(windowIdentifier(window))
        refreshStatusItem()
    }

    @objc private func handleWindowWillClose(_ notification: Notification) {
        guard let window = notification.object as? NSWindow else { return }
        trackedWorkspaceWindows.removeAll { $0 === window }
        model.registerWorkspaceWindowRestoredOrClosed(windowIdentifier(window))
        refreshStatusItem()
    }

    private func isTrackableWorkspaceWindow(_ window: NSWindow) -> Bool {
        if window is NSPanel {
            return false
        }
        let identifier = window.identifier?.rawValue ?? ""
        let isAuxiliary = identifier.contains("about")
            || identifier.contains("settings")
            || identifier.contains("connection-center")
        if isAuxiliary {
            return false
        }
        return window.canBecomeMain
    }

    private func windowIdentifier(_ window: NSWindow) -> String {
        String(window.windowNumber)
    }

    private func refreshStatusItem() {
        if model.shouldShowStatusItem {
            let item = statusItem ?? NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
            statusItem = item
            if let button = item.button {
                let image = AppAssets.menuBarTemplateImage(for: model.effectiveStatusState)
                let label = AccessibilityHelpers.menuBarStatusDescription(for: model.effectiveStatusState)
                button.image = image
                button.toolTip = label
                button.setAccessibilityLabel(label)
            }
            item.menu = buildSanitizedMenu()
        } else if let existing = statusItem {
            NSStatusBar.system.removeStatusItem(existing)
            statusItem = nil
        }
    }

    private func buildSanitizedMenu() -> NSMenu {
        let menu = NSMenu()
        let showItem = NSMenuItem(
            title: AppStrings.localized("menubar.show"),
            action: #selector(restoreAllWorkspaceWindows),
            keyEquivalent: ""
        )
        showItem.target = self
        menu.addItem(showItem)

        let hubItem = NSMenuItem(
            title: "显示连接中心",
            action: #selector(showConnectionCenter),
            keyEquivalent: ""
        )
        hubItem.target = self
        menu.addItem(hubItem)

        let workspaceCount = max(trackedWorkspaceWindows.count, model.minimizedWorkspaceWindowIDs.count)
        if workspaceCount > 1 {
            menu.addItem(.separator())
            for idx in 1 ... workspaceCount {
                let winItem = NSMenuItem(
                    title: "工作窗口 \(idx)",
                    action: #selector(restoreWorkspaceWindowAtIndex(_:)),
                    keyEquivalent: ""
                )
                winItem.tag = idx - 1
                winItem.target = self
                menu.addItem(winItem)
            }
        }

        menu.addItem(.separator())
        let settingsItem = NSMenuItem(
            title: "设置…",
            action: #selector(openSettingsFromMenu),
            keyEquivalent: ","
        )
        settingsItem.target = self
        menu.addItem(settingsItem)

        let quitItem = NSMenuItem(
            title: "退出 TableRay",
            action: #selector(NSApplication.terminate(_:)),
            keyEquivalent: "q"
        )
        menu.addItem(quitItem)
        return menu
    }

    @objc private func restoreAllWorkspaceWindows() {
        // Strictly restores windows without triggering automatic reconnect or query re-execution.
        NSApplication.shared.activate(ignoringOtherApps: true)
        for window in trackedWorkspaceWindows where window.isMiniaturized {
            window.deminiaturize(nil)
        }
    }

    @objc private func showConnectionCenter() {
        onShowConnectionCenter?()
    }

    @objc private func openSettingsFromMenu() {
        onOpenSettings?()
    }

    @objc private func restoreWorkspaceWindowAtIndex(_ sender: NSMenuItem) {
        NSApplication.shared.activate(ignoringOtherApps: true)
        let idx = sender.tag
        if idx >= 0, idx < trackedWorkspaceWindows.count {
            trackedWorkspaceWindows[idx].deminiaturize(nil)
        }
    }
}
