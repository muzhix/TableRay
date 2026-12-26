import AppKit
import SwiftUI

/// Lifecycle bootstrap hook invoked by `TableRayShell`.
@MainActor
public enum TableRayBootstrap {
    public static func didFinishLaunching() {
        // Expanded in M1-03 with StatusBarController & multi-window AppCoordinator.
    }
}

/// Top-level SwiftUI scenes exposed to the thin `TableRayShell` entry point.
public enum TableRayAppScenes {
    @MainActor
    @SceneBuilder
    public static func makeMainScenes() -> some Scene {
        WindowGroup("TableRay") {
            RootShellView()
        }
        .defaultSize(width: 1280, height: 800)

        Window("About TableRay", id: "about") {
            AboutWindowView()
        }
        .windowResizability(.contentSize)
    }
}

public struct RootShellView: View {
    private let channelEnv = ChannelEnvironment.current()
    @State private var engineSummary: String = "Initializing Rust Core Engine…"

    public init() {}

    public var body: some View {
        VStack(spacing: SemanticTokens.spacingLG) {
            Image(nsImage: AppAssets.artworkImage())
                .resizable()
                .scaledToFit()
                .frame(width: 96, height: 96)
                .accessibilityLabel("TableRay")

            Text(AppStrings.localized("brand.name"))
                .font(.largeTitle.weight(.semibold))

            Text(AppStrings.localized("brand.tagline"))
                .font(.body)
                .foregroundStyle(SemanticTokens.secondaryText)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 460)

            Text("Channel: \(channelEnv.channel.rawValue) · \(engineSummary)")
                .font(.caption.monospaced())
                .foregroundStyle(SemanticTokens.tertiaryText)
        }
        .padding(32)
        .frame(minWidth: 640, minHeight: 420)
        .task {
            do {
                let client = try EngineClient(dataDir: channelEnv.dataDirectoryURL)
                let meta = client.engineMetadata()
                engineSummary = "\(meta.contractNamespace) v\(meta.engineVersion)"
            } catch {
                engineSummary = "Engine init error: \(error.localizedDescription)"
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
