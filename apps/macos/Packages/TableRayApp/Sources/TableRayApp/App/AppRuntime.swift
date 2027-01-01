import AppKit
import Foundation
import Observation
import SwiftUI

/// Stable SwiftUI scene identifiers for TableRay's single-hub + multi-workspace architecture.
public enum TableRaySceneID {
    public static let connectionCenter = "connection-center"
    public static let workspace = "workspace"
    public static let schemaCompare = "schema-compare"
    public static let about = "about"
}

/// Codable launch payload passed to `WindowGroup(id: TableRaySceneID.workspace, for:)`.
/// Strictly omits credentials and passwords so macOS window restoration never persists secrets.
public struct WorkspaceWindowLaunchPayload: Hashable, Codable, Sendable {
    public let windowInstanceId: UUID
    public let connectionId: String

    public init(windowInstanceId: UUID = UUID(), connectionId: String) {
        self.windowInstanceId = windowInstanceId
        self.connectionId = connectionId
    }
}

/// Outcome of requesting to open a connection profile in a workspace window.
public enum WorkspaceLaunchOutcome: Equatable, Sendable {
    case focusedExisting(UUID)
    case openedNew(UUID)
    case engineUnavailable
}

/// Runtime entry tracking a single live connected workspace window.
@MainActor
public final class ActiveWorkspaceEntry {
    public let windowInstanceId: UUID
    public let connectionId: String
    public let controller: ConnectedWorkspaceController
    public weak var window: NSWindow?
    var closeDelegate: WorkspaceWindowCloseDelegate?
    var bypassCloseGuardOnce = false

    public init(
        windowInstanceId: UUID,
        connectionId: String,
        controller: ConnectedWorkspaceController
    ) {
        self.windowInstanceId = windowInstanceId
        self.connectionId = connectionId
        self.controller = controller
    }
}

/// Application-wide singleton runtime sharing one `EngineClient`, one `AppleKeychainStore`,
/// and the live registry of open workspace windows (`blueprint.md §9.1`).
@MainActor
@Observable
public final class AppRuntime {
    public static let shared = AppRuntime()

    public let channelEnv: ChannelEnvironment
    public let keychainStore: AppleKeychainStore
    public let preferences: AppPreferencesStore
    public private(set) var engineClient: EngineClient?
    public private(set) var initError: String?
    public private(set) var openWorkspaces: [UUID: ActiveWorkspaceEntry] = [:]
    public private(set) var recentConnectionIds: [String] = []
    public private(set) var profileChangeGeneration: UInt64 = 0

    @ObservationIgnored
    public var openConnectionCenterHandler: (() -> Void)?
    @ObservationIgnored
    public var openWorkspaceWindowHandler: ((WorkspaceWindowLaunchPayload) -> Void)?
    @ObservationIgnored
    public var openSchemaCompareHandler: ((SchemaCompareLaunchPayload) -> Void)?
    @ObservationIgnored
    public var openSettingsHandler: (() -> Void)?
    @ObservationIgnored
    var hidConnectionCenterAutomatically = false

    private let recentStorageKey: String

    public init(
        channelEnv: ChannelEnvironment = .current(),
        userDefaults: UserDefaults = .standard,
        applyPreferenceSideEffects: Bool = true
    ) {
        self.channelEnv = channelEnv
        keychainStore = AppleKeychainStore(channelEnvironment: channelEnv)
        preferences = AppPreferencesStore(
            channelEnv: channelEnv,
            userDefaults: userDefaults,
            applySideEffects: applyPreferenceSideEffects
        )
        recentStorageKey = "\(channelEnv.bundleIdentifier).recentConnectionIds"
        recentConnectionIds = userDefaults.stringArray(forKey: recentStorageKey) ?? []
        bootstrapEngineIfNeeded()
    }

    public func bootstrapEngineIfNeeded() {
        guard engineClient == nil else { return }
        do {
            engineClient = try EngineClient(dataDir: channelEnv.dataDirectoryURL)
            initError = nil
        } catch {
            initError = error.localizedDescription
        }
    }

    /// Opens a workspace window for `profile` or focuses an already open window for the same `connectionId`
    /// unless `forceNewWindow` is explicitly requested.
    @discardableResult
    public func openOrFocusWorkspace(
        profile: AppConnectionProfile,
        password: String,
        sshPassword: String? = nil,
        forceNewWindow: Bool = false
    ) -> WorkspaceLaunchOutcome {
        bootstrapEngineIfNeeded()
        guard let engineClient else { return .engineUnavailable }

        recordRecentConnection(profile.connectionId)

        let existing = openWorkspaces.values.first { $0.connectionId == profile.connectionId }
        if !forceNewWindow, let existing {
            focusWindow(existing.window)
            hideConnectionCenterIfAutoHideEnabled()
            return .focusedExisting(existing.windowInstanceId)
        }

        let instanceId = UUID()
        let controller = ConnectedWorkspaceController(
            profile: profile,
            password: password,
            sshPassword: sshPassword,
            engine: engineClient
        )
        let entry = ActiveWorkspaceEntry(
            windowInstanceId: instanceId,
            connectionId: profile.connectionId,
            controller: controller
        )
        openWorkspaces[instanceId] = entry

        let payload = WorkspaceWindowLaunchPayload(
            windowInstanceId: instanceId,
            connectionId: profile.connectionId
        )
        openWorkspaceWindowHandler?(payload)
        hideConnectionCenterIfAutoHideEnabled()
        return .openedNew(instanceId)
    }

    public func workspaceEntry(for instanceId: UUID) -> ActiveWorkspaceEntry? {
        openWorkspaces[instanceId]
    }

    public func bindWindow(_ window: NSWindow, for instanceId: UUID) {
        guard let entry = openWorkspaces[instanceId] else { return }
        entry.window = window
        window.title = Self.workspaceWindowTitle(for: entry.controller.profile)
        if let existingProxy = entry.closeDelegate {
            if window.delegate !== existingProxy {
                if let current = window.delegate, !(current is WorkspaceWindowCloseDelegate) {
                    existingProxy.forwardedDelegate = current
                }
                window.delegate = existingProxy
            }
        } else {
            let originalDelegate = (window.delegate is WorkspaceWindowCloseDelegate) ? nil : window.delegate
            let delegate = WorkspaceWindowCloseDelegate(
                instanceId: instanceId,
                runtime: self,
                forwardedDelegate: originalDelegate
            )
            entry.closeDelegate = delegate
            window.delegate = delegate
        }
    }

    func removeWorkspaceEntry(instanceId: UUID) -> ActiveWorkspaceEntry? {
        openWorkspaces.removeValue(forKey: instanceId)
    }

    public func unregisterWorkspace(instanceId: UUID) {
        openWorkspaces.removeValue(forKey: instanceId)
        refreshGlobalStatusBarActivity()
    }

    public func openWorkspaceCount(forConnectionId connectionId: String) -> Int {
        openWorkspaces.values.filter { $0.connectionId == connectionId }.count
    }

    public var activeConnectionIds: Set<String> {
        Set(openWorkspaces.values.map(\.connectionId))
    }

    @discardableResult
    public func focusFirstWorkspace(forConnectionId connectionId: String) -> Bool {
        guard let entry = openWorkspaces.values.first(where: { $0.connectionId == connectionId }) else {
            return false
        }
        focusWindow(entry.window)
        return true
    }

    /// Synchronizes display-only profile edits to live workspace windows and flags revision-incrementing edits.
    public func notifyProfileUpdated(_ updated: AppConnectionProfile, revisionIncremented: Bool) {
        profileChangeGeneration &+= 1
        for entry in openWorkspaces.values where entry.connectionId == updated.connectionId {
            if revisionIncremented {
                entry.controller.pendingRevisionUpdateBanner =
                    "连接配置已更新至 r\(updated.configRevision)，请重新连接或重开窗口以应用新配置"
            } else {
                entry.controller.profile = updated
                entry.window?.title = Self.workspaceWindowTitle(for: updated)
            }
        }
    }

    public func notifyProfileDeleted(_ connectionId: String) {
        profileChangeGeneration &+= 1
        recentConnectionIds.removeAll { $0 == connectionId }
        UserDefaults.standard.set(recentConnectionIds, forKey: recentStorageKey)
    }

    public func showConnectionCenter() {
        hidConnectionCenterAutomatically = false
        NSApp?.activate(ignoringOtherApps: true)
        if let existingHub = connectionCenterWindow() {
            if existingHub.isMiniaturized {
                existingHub.deminiaturize(nil)
            }
            existingHub.makeKeyAndOrderFront(nil)
            return
        }
        openConnectionCenterHandler?()
    }

    public func openSettingsWindow() {
        NSApp?.activate(ignoringOtherApps: true)
        if let openSettingsHandler {
            openSettingsHandler()
            return
        }
        NSApp?.sendAction(Selector(("showSettingsWindow:")), to: nil, from: nil)
    }

    func hideConnectionCenterIfAutoHideEnabled() {
        guard preferences.hideConnectionCenterOnWorkspaceOpen, let existingHub = connectionCenterWindow(),
              existingHub.isVisible else { return }
        hidConnectionCenterAutomatically = true
        existingHub.orderOut(nil)
    }

    func restoreConnectionCenterIfAutoHidden() {
        guard hidConnectionCenterAutomatically, openWorkspaces.isEmpty else { return }
        hidConnectionCenterAutomatically = false
        showConnectionCenter()
    }

    private func connectionCenterWindow() -> NSWindow? {
        NSApp?.windows.first { win in
            let id = win.identifier?.rawValue ?? ""
            return id.contains(TableRaySceneID.connectionCenter)
        }
    }

    /// Builds the native macOS Dock right-click menu exposing active workspace windows and "显示连接中心".
    public func buildDockMenu() -> NSMenu {
        let menu = NSMenu()
        let activeEntries = openWorkspaces.values.sorted { lhs, rhs in
            lhs.controller.profile.name
                .localizedCaseInsensitiveCompare(rhs.controller.profile.name) == .orderedAscending
        }

        if !activeEntries.isEmpty {
            for entry in activeEntries {
                let title = Self.workspaceWindowTitle(for: entry.controller.profile)
                let item = NSMenuItem(
                    title: title,
                    action: #selector(DockMenuActionProxy.focusWorkspaceFromMenu(_:)),
                    keyEquivalent: ""
                )
                item.representedObject = entry.windowInstanceId
                item.target = DockMenuActionProxy.shared
                menu.addItem(item)
            }
            menu.addItem(.separator())
        }

        let hubItem = NSMenuItem(
            title: "显示连接中心",
            action: #selector(DockMenuActionProxy.showConnectionCenterFromMenu),
            keyEquivalent: ""
        )
        hubItem.target = DockMenuActionProxy.shared
        menu.addItem(hubItem)
        return menu
    }

    public static func workspaceWindowTitle(for profile: AppConnectionProfile) -> String {
        "\(profile.environmentTag.name) · \(profile.name)"
    }

    private func recordRecentConnection(_ connectionId: String) {
        var updated = recentConnectionIds.filter { $0 != connectionId }
        updated.insert(connectionId, at: 0)
        if updated.count > 20 {
            updated = Array(updated.prefix(20))
        }
        recentConnectionIds = updated
        UserDefaults.standard.set(updated, forKey: recentStorageKey)
    }

    func focusWindow(_ window: NSWindow?) {
        NSApplication.shared.activate(ignoringOtherApps: true)
        guard let window else { return }
        if window.isMiniaturized {
            window.deminiaturize(nil)
        }
        window.makeKeyAndOrderFront(nil)
    }
}

@MainActor
private final class DockMenuActionProxy: NSObject {
    static let shared = DockMenuActionProxy()

    @objc func showConnectionCenterFromMenu() {
        AppRuntime.shared.showConnectionCenter()
    }

    @objc func focusWorkspaceFromMenu(_ sender: NSMenuItem) {
        guard let instanceId = sender.representedObject as? UUID,
              let entry = AppRuntime.shared.workspaceEntry(for: instanceId)
        else { return }
        NSApplication.shared.activate(ignoringOtherApps: true)
        if let window = entry.window {
            if window.isMiniaturized {
                window.deminiaturize(nil)
            }
            window.makeKeyAndOrderFront(nil)
        }
    }
}

/// Bridges an underlying `NSWindow` reference back to `AppRuntime` without polluting AppKit responder chains.
struct WindowReferenceAccessor: NSViewRepresentable {
    let onResolve: (NSWindow) -> Void

    func makeNSView(context _: Context) -> NSView {
        let view = WindowObservingView()
        view.onWindowAttached = onResolve
        return view
    }

    func updateNSView(_ nsView: NSView, context _: Context) {
        if let observingView = nsView as? WindowObservingView {
            observingView.onWindowAttached = onResolve
        }
        if let window = nsView.window {
            onResolve(window)
        }
    }
}

private final class WindowObservingView: NSView {
    var onWindowAttached: ((NSWindow) -> Void)?

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let window {
            onWindowAttached?(window)
        }
    }
}
