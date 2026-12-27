import SwiftUI

/// Offline-capable first-launch screen presenting official brand artwork and primary actions (DESIGN.md §5.1).
public struct WelcomeView: View {
    public let onCreateConnection: () -> Void
    public let onImportSanitizedProfiles: () -> Void

    public init(
        onCreateConnection: @escaping () -> Void,
        onImportSanitizedProfiles: @escaping () -> Void
    ) {
        self.onCreateConnection = onCreateConnection
        self.onImportSanitizedProfiles = onImportSanitizedProfiles
    }

    public var body: some View {
        VStack(spacing: SemanticTokens.spacingLG) {
            Spacer()
            Image(nsImage: AppAssets.artworkImage())
                .resizable()
                .scaledToFit()
                .frame(width: 92, height: 92)
                .accessibilityLabel("TableRay 标志")

            VStack(spacing: SemanticTokens.spacingXS) {
                Text(AppStrings.localized("brand.name"))
                    .font(.largeTitle.weight(.semibold))
                Text(AppStrings.localized("brand.tagline"))
                    .font(.callout)
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 440)
            }

            VStack(spacing: SemanticTokens.spacingSM) {
                Button(action: onCreateConnection) {
                    Label("新建连接配置", systemImage: "plus.circle.fill")
                        .frame(width: 240)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .keyboardShortcut(.defaultAction)

                Button(action: onImportSanitizedProfiles) {
                    Label("导入无密码清单", systemImage: "square.and.arrow.down")
                }
                .controlSize(.regular)
            }

            Text("完全离线可用 · 凭据仅存于本机 Keychain，绝不上传云端")
                .font(.caption)
                .foregroundStyle(SemanticTokens.tertiaryText)
            Spacer()
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(SemanticTokens.windowBackground)
    }
}
