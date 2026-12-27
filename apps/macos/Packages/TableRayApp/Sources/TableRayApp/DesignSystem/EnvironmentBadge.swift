import SwiftUI

/// Tri-modal environment indicator (symbol + explicit label + macOS semantic color, DESIGN.md §3.1).
public struct EnvironmentBadge: View {
    public let tag: EnvironmentTag
    public let safetyProfile: AppSafetyProfile
    public let isDemoData: Bool

    public init(tag: EnvironmentTag, safetyProfile: AppSafetyProfile, isDemoData: Bool) {
        self.tag = tag
        self.safetyProfile = safetyProfile
        self.isDemoData = isDemoData
    }

    public var body: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            HStack(spacing: SemanticTokens.spacingXS) {
                Image(systemName: tag.symbolName)
                    .font(.caption2)
                Text(tag.name)
                    .font(.caption.weight(.semibold))
            }
            .foregroundStyle(toneColor)
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(toneColor.opacity(0.14), in: Capsule())
            .accessibilityLabel("环境 \(tag.name)")

            if safetyProfile != .standard {
                HStack(spacing: SemanticTokens.spacingXS) {
                    Image(systemName: safetyProfile == .readOnlyGuard ? "lock.fill" : "shield.fill")
                        .font(.caption2)
                    Text(safetyProfile.rawValue)
                        .font(.caption.weight(.medium))
                }
                .foregroundStyle(
                    safetyProfile == .protected
                        ? SemanticTokens.warningAccent
                        : SemanticTokens.secondaryText
                )
                .padding(.horizontal, 7)
                .padding(.vertical, 3)
                .background(SemanticTokens.controlBackground, in: Capsule())
                .accessibilityLabel("安全护栏 \(safetyProfile.rawValue)")
            }

            if isDemoData {
                HStack(spacing: SemanticTokens.spacingXS) {
                    Image(systemName: "sparkles")
                        .font(.caption2)
                    Text("演示数据")
                        .font(.caption.weight(.medium))
                }
                .foregroundStyle(SemanticTokens.secondaryText)
                .padding(.horizontal, 7)
                .padding(.vertical, 3)
                .background(SemanticTokens.controlBackground, in: Capsule())
                .accessibilityLabel("当前展示为离线合成演示数据")
            }
        }
    }

    private var toneColor: Color {
        switch tag.tone {
        case .dev: SemanticTokens.environmentDev
        case .test: SemanticTokens.environmentTest
        case .staging: SemanticTokens.environmentStaging
        case .prod: SemanticTokens.environmentProd
        }
    }
}
