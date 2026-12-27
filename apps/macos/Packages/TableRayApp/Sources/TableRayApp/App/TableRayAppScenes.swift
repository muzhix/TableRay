import AppKit
import SwiftUI

/// Lifecycle bootstrap hook invoked by `TableRayShell`.
@MainActor
public enum TableRayBootstrap {
    public static func didFinishLaunching() {
        AppRuntime.shared.bootstrapEngineIfNeeded()
        StatusBarController.shared.onShowConnectionCenter = {
            AppRuntime.shared.showConnectionCenter()
        }
        StatusBarController.shared.startObservingWindows()
    }

    public static func makeDockMenu() -> NSMenu {
        AppRuntime.shared.buildDockMenu()
    }

    public static func handleDockReopen(hasVisibleWindows: Bool) -> Bool {
        if !hasVisibleWindows {
            AppRuntime.shared.showConnectionCenter()
        }
        return true
    }
}

/// Top-level SwiftUI scenes exposed to the thin `TableRayShell` entry point (`blueprint.md §9.1`).
public enum TableRayAppScenes {
    @MainActor
    @SceneBuilder
    public static func makeMainScenes() -> some Scene {
        Window("TableRay · 连接中心", id: TableRaySceneID.connectionCenter) {
            ConnectionCenterSceneHost()
        }
        .defaultSize(width: 840, height: 540)
        .windowToolbarStyle(.unified(showsTitle: false))
        .commands {
            TableRayWindowCommands()
        }

        WindowGroup("工作窗口", id: TableRaySceneID.workspace, for: WorkspaceWindowLaunchPayload.self) { $payload in
            WorkspaceSceneHost(payload: payload)
        }
        .defaultSize(width: 1280, height: 800)
        .windowToolbarStyle(.unified(showsTitle: false))

        Window("TableRay · 合成演示", id: TableRaySceneID.demoWorkspace) {
            DemoWorkspaceSceneHost()
        }
        .defaultSize(width: 1280, height: 800)
        .windowToolbarStyle(.unified(showsTitle: false))

        Window("About TableRay", id: TableRaySceneID.about) {
            AboutWindowView()
        }
        .windowResizability(.contentSize)
    }
}

private struct TableRayWindowCommands: Commands {
    @Environment(\.openWindow) private var openWindow

    var body: some Commands {
        CommandGroup(after: .windowArrangement) {
            Button("显示连接中心") {
                AppRuntime.shared.openConnectionCenterHandler = {
                    openWindow(id: TableRaySceneID.connectionCenter)
                }
                AppRuntime.shared.showConnectionCenter()
            }
            .keyboardShortcut("0", modifiers: [.command, .shift])
        }
    }
}

private struct ConnectionCenterSceneHost: View {
    @Environment(\.openWindow) private var openWindow
    @State private var runtime = AppRuntime.shared

    var body: some View {
        Group {
            if let engineClient = runtime.engineClient {
                ConnectionCenterView(
                    engine: engineClient,
                    keychain: runtime.keychainStore,
                    runtime: runtime,
                    onOpenWorkspace: { profile, password, forceNewWindow in
                        registerSceneHandlers()
                        runtime.openOrFocusWorkspace(
                            profile: profile,
                            password: password,
                            forceNewWindow: forceNewWindow
                        )
                    },
                    onEnterDemo: {
                        registerSceneHandlers()
                        runtime.showDemoWorkspace()
                    }
                )
            } else {
                VStack(spacing: SemanticTokens.spacingSM) {
                    ProgressView("正在初始化 TableRay 核心引擎…")
                    if let initError = runtime.initError {
                        Text(initError)
                            .font(.caption)
                            .foregroundStyle(SemanticTokens.dangerAccent)
                    }
                }
                .frame(minWidth: 720, minHeight: 460)
            }
        }
        .onAppear {
            runtime.bootstrapEngineIfNeeded()
            registerSceneHandlers()
        }
    }

    private func registerSceneHandlers() {
        runtime.openConnectionCenterHandler = {
            openWindow(id: TableRaySceneID.connectionCenter)
        }
        runtime.openWorkspaceWindowHandler = { payload in
            openWindow(id: TableRaySceneID.workspace, value: payload)
        }
        runtime.openDemoWorkspaceHandler = {
            openWindow(id: TableRaySceneID.demoWorkspace)
        }
    }
}

private struct WorkspaceSceneHost: View {
    let payload: WorkspaceWindowLaunchPayload?
    @Environment(\.openWindow) private var openWindow
    @Environment(\.dismissWindow) private var dismissWindow
    @State private var runtime = AppRuntime.shared

    var body: some View {
        Group {
            if let payload, let entry = runtime.workspaceEntry(for: payload.windowInstanceId) {
                ConnectedWorkspaceView(
                    controller: entry.controller,
                    onShowConnectionCenter: {
                        runtime.openConnectionCenterHandler = {
                            openWindow(id: TableRaySceneID.connectionCenter)
                        }
                        runtime.showConnectionCenter()
                    }
                )
                .background(
                    WindowReferenceAccessor { window in
                        runtime.bindWindow(window, for: payload.windowInstanceId)
                    }
                )
                .onDisappear {
                    runtime.unregisterWorkspace(instanceId: payload.windowInstanceId)
                }
            } else {
                // Restored window after restart: never auto-reconnect (DESIGN.md §6.2).
                VStack(spacing: SemanticTokens.spacingMD) {
                    Image(systemName: "rectangle.stack")
                        .font(.system(size: 32, weight: .light))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                    Text("此工作窗口尚未建立会话")
                        .font(.headline)
                    Text("为保障安全，重启后不会自动重连数据库。请从连接中心显式打开工作窗口。")
                        .font(.callout)
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: 380)
                    HStack(spacing: SemanticTokens.spacingSM) {
                        Button("显示连接中心") {
                            openWindow(id: TableRaySceneID.connectionCenter)
                        }
                        .buttonStyle(.borderedProminent)
                        Button("关闭窗口") {
                            dismissWindow()
                        }
                    }
                }
                .padding(32)
                .frame(minWidth: 640, minHeight: 420)
            }
        }
        .onAppear {
            runtime.openConnectionCenterHandler = {
                openWindow(id: TableRaySceneID.connectionCenter)
            }
            runtime.openWorkspaceWindowHandler = { nextPayload in
                openWindow(id: TableRaySceneID.workspace, value: nextPayload)
            }
        }
    }
}

private struct DemoWorkspaceSceneHost: View {
    @State private var runtime = AppRuntime.shared
    @State private var demoStore = WorkspaceStore(source: SyntheticDemoSource())
    @State private var liveSource: LiveEngineGridSource?

    var body: some View {
        WorkspaceView(store: demoStore, onToggleLiveSource: toggleDemoSource)
            .onDisappear {
                Task { await liveSource?.closeAllSessions() }
            }
    }

    private func toggleDemoSource() {
        Task {
            if demoStore.isDemoSource {
                runtime.bootstrapEngineIfNeeded()
                guard let client = runtime.engineClient else {
                    demoStore.statusMessage = runtime.initError ?? "核心引擎不可用"
                    return
                }
                let live = LiveEngineGridSource(engine: client)
                liveSource = live
                await demoStore.switchSource(live)
            } else {
                await demoStore.switchSource(SyntheticDemoSource())
            }
        }
    }
}

public struct AboutWindowView: View {
    public init() {}

    public var body: some View {
        VStack(spacing: SemanticTokens.spacingMD) {
            Image(nsImage: AppAssets.artworkImage())
                .resizable()
                .scaledToFit()
                .frame(width: 84, height: 84)
            Text(AppStrings.localized("brand.name"))
                .font(.title2.weight(.semibold))
            Text(AppStrings.localized("brand.tagline"))
                .font(.callout)
                .foregroundStyle(SemanticTokens.secondaryText)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 360)
        }
        .padding(24)
    }
}
