import SwiftUI

/// Offline-capable first-launch screen presenting official brand artwork, primary actions,
/// and a bottom-left Settings gear button position-aligned with the launcher sidebar (`DESIGN.md §5.1`).
public struct WelcomeView: View {
    public let onCreateConnection: () -> Void
    public let onImportSanitizedProfiles: () -> Void
    public let onOpenSettings: (() -> Void)?

    @State private var isHoveringSettings = false

    public init(
        onCreateConnection: @escaping () -> Void,
        onImportSanitizedProfiles: @escaping () -> Void,
        onOpenSettings: (() -> Void)? = nil
    ) {
        self.onCreateConnection = onCreateConnection
        self.onImportSanitizedProfiles = onImportSanitizedProfiles
        self.onOpenSettings = onOpenSettings
    }

    public var body: some View {
        VStack(spacing: SemanticTokens.spacingLG) {
            Spacer()
            TableRayArtworkView(size: 92)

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
        .overlay(alignment: .bottomLeading) {
            if let onOpenSettings {
                welcomeSettingsGear(action: onOpenSettings)
                    .padding(.leading, 10)
                    .padding(.bottom, 8)
            }
        }
    }

    private func welcomeSettingsGear(action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: "gearshape")
                .font(.system(size: 13.5, weight: .regular))
                .foregroundStyle(isHoveringSettings ? SemanticTokens.primaryText : SemanticTokens.secondaryText)
                .frame(width: 30, height: 28)
                .background(
                    isHoveringSettings ? SemanticTokens.primaryText.opacity(0.08) : Color.clear,
                    in: RoundedRectangle(cornerRadius: 6)
                )
                .contentShape(RoundedRectangle(cornerRadius: 6))
        }
        .buttonStyle(.plain)
        .accessibilityLabel("设置… (⌘,)")
        .onHover { isHoveringSettings = $0 }
        .overlay(alignment: .topLeading) {
            if isHoveringSettings {
                Text("设置… (⌘,)")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(SemanticTokens.primaryText)
                    .lineLimit(1)
                    .fixedSize()
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(SemanticTokens.floatingOverlaySurface, in: RoundedRectangle(cornerRadius: 6))
                    .overlay(
                        RoundedRectangle(cornerRadius: 6)
                            .strokeBorder(SemanticTokens.borderDefault, lineWidth: 0.75)
                    )
                    .shadow(color: SemanticTokens.floatingShadowColor, radius: 5, y: 2)
                    .offset(y: -30)
                    .allowsHitTesting(false)
                    .transition(.opacity)
            }
        }
        .animation(AppMotion.animation(.easeOut(duration: 0.12)), value: isHoveringSettings)
    }
}
