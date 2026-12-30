import SwiftUI

/// Visual miniature macOS window thumbnail for selecting Light / Dark / System appearance
/// (`docs/appearance-and-settings-design.md §3.1`), built solely on dynamic `SemanticTokens`
/// rendered under explicit `colorScheme` environments (zero hardcoded RGB literals).
struct AppearancePreviewCard: View {
    let mode: AppAppearanceMode
    let isSelected: Bool
    let onSelect: () -> Void

    @State private var isHovering = false

    var body: some View {
        Button(action: onSelect) {
            VStack(spacing: 6) {
                thumbnail
                    .frame(width: 112, height: 68)
                    .clipShape(RoundedRectangle(cornerRadius: 8))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8)
                            .strokeBorder(
                                isSelected ? SemanticTokens.interactiveAccent : SemanticTokens.borderDefault,
                                lineWidth: isSelected ? 2 : 0.75
                            )
                    )
                    .shadow(
                        color: isSelected
                            ? SemanticTokens.interactiveAccent.opacity(0.22)
                            : SemanticTokens.elevatedShadowColor,
                        radius: isSelected ? 3 : 1,
                        y: 1
                    )

                HStack(spacing: 4) {
                    Image(systemName: isSelected ? "checkmark.circle.fill" : "circle")
                        .font(.system(size: 11))
                        .foregroundStyle(isSelected ? SemanticTokens.interactiveAccent : SemanticTokens.tertiaryText)
                    Text(mode.displayTitle)
                        .font(.system(size: 12, weight: isSelected ? .semibold : .regular))
                        .foregroundStyle(SemanticTokens.primaryText)
                }
            }
            .padding(4)
            .background(
                isHovering && !isSelected ? SemanticTokens.subtleSurface : Color.clear,
                in: RoundedRectangle(cornerRadius: 10)
            )
            .contentShape(RoundedRectangle(cornerRadius: 10))
        }
        .buttonStyle(.plain)
        .onHover { isHovering = $0 }
        .accessibilityLabel("外观：\(mode.displayTitle)")
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }

    @ViewBuilder
    private var thumbnail: some View {
        switch mode {
        case .light:
            miniWindowMockup
                .environment(\.colorScheme, .light)
        case .dark:
            miniWindowMockup
                .environment(\.colorScheme, .dark)
        case .system:
            HStack(spacing: 0) {
                miniWindowMockup
                    .frame(width: 112, height: 68)
                    .frame(width: 56, alignment: .leading)
                    .clipped()
                    .environment(\.colorScheme, .light)
                miniWindowMockup
                    .frame(width: 112, height: 68)
                    .frame(width: 56, alignment: .trailing)
                    .clipped()
                    .environment(\.colorScheme, .dark)
            }
            .overlay(alignment: .center) {
                Rectangle()
                    .fill(SemanticTokens.separator)
                    .frame(width: 1)
            }
        }
    }

    private var miniWindowMockup: some View {
        VStack(spacing: 0) {
            HStack(spacing: 3) {
                Circle().fill(SemanticTokens.dangerAccent.opacity(0.8)).frame(width: 4.5, height: 4.5)
                Circle().fill(SemanticTokens.warningAccent.opacity(0.8)).frame(width: 4.5, height: 4.5)
                Circle().fill(SemanticTokens.successAccent.opacity(0.8)).frame(width: 4.5, height: 4.5)
                Spacer()
                RoundedRectangle(cornerRadius: 2)
                    .fill(SemanticTokens.interactiveAccent.opacity(0.75))
                    .frame(width: 18, height: 5)
            }
            .padding(.horizontal, 6)
            .frame(height: 14)
            .background(SemanticTokens.windowBackground)

            Rectangle()
                .fill(SemanticTokens.separator.opacity(0.6))
                .frame(height: 0.5)

            HStack(spacing: 0) {
                VStack(alignment: .leading, spacing: 4) {
                    RoundedRectangle(cornerRadius: 1.5)
                        .fill(SemanticTokens.interactiveAccent.opacity(0.35))
                        .frame(height: 5)
                    RoundedRectangle(cornerRadius: 1.5)
                        .fill(SemanticTokens.tertiaryText.opacity(0.35))
                        .frame(width: 18, height: 4)
                    RoundedRectangle(cornerRadius: 1.5)
                        .fill(SemanticTokens.tertiaryText.opacity(0.28))
                        .frame(width: 22, height: 4)
                    Spacer()
                }
                .padding(5)
                .frame(width: 34)
                .background(SemanticTokens.sidebarBackground)

                Rectangle()
                    .fill(SemanticTokens.separator.opacity(0.5))
                    .frame(width: 0.5)

                VStack(alignment: .leading, spacing: 4) {
                    RoundedRectangle(cornerRadius: 2.5)
                        .fill(SemanticTokens.elevatedCardSurface)
                        .overlay(
                            RoundedRectangle(cornerRadius: 2.5)
                                .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.5)
                        )
                        .frame(height: 14)
                    RoundedRectangle(cornerRadius: 2.5)
                        .fill(SemanticTokens.elevatedCardSurface)
                        .overlay(
                            RoundedRectangle(cornerRadius: 2.5)
                                .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.5)
                        )
                        .frame(height: 14)
                    Spacer()
                }
                .padding(5)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(SemanticTokens.windowBackground)
            }
        }
    }
}
