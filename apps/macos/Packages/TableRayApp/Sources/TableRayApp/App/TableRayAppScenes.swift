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

        Window("About TableRay", id: "about") {
            AboutWindowView()
        }
        .windowResizability(.contentSize)
    }
}

public struct RootWorkspaceContainerView: View {
    private let channelEnv = ChannelEnvironment.current()
    @State private var store = WorkspaceStore(source: SyntheticDemoSource())
    @State private var liveSource: LiveEngineGridSource?

    public init() {}

    public var body: some View {
        WorkspaceView(store: store, onToggleLiveSource: toggleSource)
            .onDisappear {
                Task { await liveSource?.closeAllSessions() }
            }
    }

    private func toggleSource() {
        Task {
            if store.isDemoSource {
                do {
                    let client = try EngineClient(dataDir: channelEnv.dataDirectoryURL)
                    let live = LiveEngineGridSource(engine: client)
                    liveSource = live
                    await store.switchSource(live)
                } catch {
                    store.statusMessage = "初始化引擎失败：\(error.localizedDescription)"
                }
            } else {
                await store.switchSource(SyntheticDemoSource())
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
