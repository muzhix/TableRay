import AppKit
import SwiftUI

/// Single L2 elevated database engine card used inside the two-step New Connection picker (`ADR-0015`).
struct EnginePickerCard: View {
    let entry: AppEngineCatalogEntry
    let isSelected: Bool
    let onSelect: () -> Void
    let onConfirm: () -> Void

    @State private var isHovering = false
    @State private var lastTapDate: Date = .distantPast

    var body: some View {
        HStack(spacing: 10) {
            EngineIconBadge(
                engineKind: entry.engineKind,
                size: 36,
                isEnabled: entry.isCompiledEnabled
            )

            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 5) {
                    Text(verbatim: entry.displayName)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(
                            entry.isCompiledEnabled
                                ? SemanticTokens.primaryText
                                : SemanticTokens.secondaryText
                        )
                        .lineLimit(1)

                    Spacer(minLength: 2)

                    trailingBadge
                }

                Text(verbatim: entry.subtitleLine)
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 10)
        .frame(minHeight: 68, alignment: .leading)
        .background(cardSurface, in: RoundedRectangle(cornerRadius: 10))
        .overlay(
            RoundedRectangle(cornerRadius: 10)
                .strokeBorder(cardBorder, lineWidth: isSelected ? 1.5 : 0.75)
        )
        .shadow(
            color: isSelected ? .clear : SemanticTokens.elevatedShadowColor,
            radius: 2,
            y: 1
        )
        .opacity(entry.isCompiledEnabled ? 1.0 : 0.62)
        .contentShape(RoundedRectangle(cornerRadius: 10))
        .onTapGesture(perform: handleTap)
        .onHover { isHovering = $0 }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(accessibilityLabelText)
        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : [.isButton])
        .accessibilityIdentifier("enginePicker.card.\(entry.engineKind.shortLabel.lowercased())")
    }

    @ViewBuilder
    private var trailingBadge: some View {
        if !entry.isCompiledEnabled {
            Text("未启用")
                .font(.system(size: 9.5, weight: .medium))
                .foregroundStyle(SemanticTokens.tertiaryText)
                .padding(.horizontal, 5)
                .padding(.vertical, 1.5)
                .background(SemanticTokens.neutralChipSurface, in: Capsule())
        } else if isSelected {
            Image(systemName: "checkmark.circle.fill")
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(SemanticTokens.interactiveAccent)
        } else if entry.isAnalyticalReadOnlyFirst {
            Text("分析只读")
                .font(.system(size: 9.5, weight: .medium))
                .foregroundStyle(SemanticTokens.secondaryText)
                .padding(.horizontal, 5)
                .padding(.vertical, 1.5)
                .background(SemanticTokens.neutralChipSurface, in: Capsule())
        }
    }

    private var cardSurface: Color {
        if isSelected {
            return SemanticTokens.selectionTintFill
        }
        if isHovering, entry.isCompiledEnabled {
            return SemanticTokens.elevatedCardHoverSurface
        }
        return SemanticTokens.elevatedCardSurface
    }

    private var cardBorder: Color {
        if isSelected {
            return SemanticTokens.interactiveAccent
        }
        if isHovering, entry.isCompiledEnabled {
            return SemanticTokens.borderDefault
        }
        return SemanticTokens.borderSubtle
    }

    private var accessibilityLabelText: String {
        let status = entry.isCompiledEnabled
            ? (entry.isAnalyticalReadOnlyFirst ? "可用，分析只读优先" : "可用")
            : "当前构建未启用"
        return "\(entry.displayName)，\(entry.subtitleLine)，\(status)"
    }

    private func handleTap() {
        let now = Date()
        let isDoubleClick = now.timeIntervalSince(lastTapDate) <= NSEvent.doubleClickInterval
        onSelect()
        if isDoubleClick, entry.isCompiledEnabled {
            lastTapDate = .distantPast
            onConfirm()
        } else {
            lastTapDate = now
        }
    }
}
