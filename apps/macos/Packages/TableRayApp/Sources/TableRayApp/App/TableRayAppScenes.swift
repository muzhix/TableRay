import AppKit
import SwiftUI

/// Lifecycle bootstrap hook invoked by `TableRayShell`.
@MainActor
public enum TableRayBootstrap {
    public static func didFinishLaunching() {
        StatusBarController.shared.startObservingWindows()
    }
}

/// Top-level SwiftUI scenes exposed to the thin `TableRayShell` entry point.
public enum TableRayAppScenes {
    @MainActor
    @SceneBuilder
    public static func makeMainScenes() -> some Scene {
        WindowGroup("TableRay") {
            RootWorkspaceContainerView()
        }
        .defaultSize(width: 1280, height: 800)
        .windowToolbarStyle(.unified(showsTitle: false))

        Window("About TableRay", id: "about") {
            AboutWindowView()
        }
        .windowResizability(.contentSize)
    }
}

public struct RootWorkspaceContainerView: View {
    private enum RootMode {
        case connectionCenter
        case connected(ConnectedWorkspaceController)
        case demoPrototype
    }

    private let channelEnv: ChannelEnvironment
    private let keychainStore: AppleKeychainStore
    @State private var engineClient: EngineClient?
    @State private var initError: String?
    @State private var mode: RootMode = .connectionCenter
    @State private var demoStore = WorkspaceStore(source: SyntheticDemoSource())
    @State private var liveSource: LiveEngineGridSource?

    public init() {
        let env = ChannelEnvironment.current()
        channelEnv = env
        keychainStore = AppleKeychainStore(channelEnvironment: env)
    }

    public var body: some View {
        Group {
            switch mode {
            case .connectionCenter:
                if let engineClient {
                    ConnectionCenterView(
                        engine: engineClient,
                        keychain: keychainStore,
                        onOpenWorkspace: { profile, password in
                            let controller = ConnectedWorkspaceController(
                                profile: profile,
                                password: password,
                                engine: engineClient
                            )
                            mode = .connected(controller)
                        },
                        onEnterDemo: { mode = .demoPrototype }
                    )
                } else {
                    VStack(spacing: SemanticTokens.spacingSM) {
                        ProgressView("正在初始化 TableRay 核心引擎…")
                        if let initError {
                            Text(initError)
                                .font(.caption)
                                .foregroundStyle(SemanticTokens.dangerAccent)
                        }
                    }
                    .frame(minWidth: 1024, minHeight: 700)
                }
            case let .connected(controller):
                ConnectedWorkspaceView(
                    controller: controller,
                    onBackToConnectionCenter: { mode = .connectionCenter }
                )
            case .demoPrototype:
                WorkspaceView(store: demoStore, onToggleLiveSource: toggleDemoSource)
            }
        }
        .onAppear {
            if engineClient == nil {
                do {
                    engineClient = try EngineClient(dataDir: channelEnv.dataDirectoryURL)
                } catch {
                    initError = error.localizedDescription
                }
            }
        }
        .onDisappear {
            Task { await liveSource?.closeAllSessions() }
        }
    }

    private func toggleDemoSource() {
        Task {
            if demoStore.isDemoSource {
                do {
                    let client = try engineClient ?? EngineClient(dataDir: channelEnv.dataDirectoryURL)
                    let live = LiveEngineGridSource(engine: client)
                    liveSource = live
                    await demoStore.switchSource(live)
                } catch {
                    demoStore.statusMessage = "初始化引擎失败：\(error.localizedDescription)"
                }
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
