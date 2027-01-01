import SwiftUI

/// Single diff row rendered inside a table group in `SchemaCompareDiffTreeView`.
/// Uses a clean left semantic accent bar (aligned with `DESIGN.md §4.2`) instead of noisy full-row tint blocks,
/// and preserves independent VoiceOver focusability for the checkbox and row detail action.
struct SchemaCompareDiffItemRow: View {
    let item: AppSchemaDiffItem
    let isSelected: Bool
    let isActive: Bool
    let onToggleCheck: () -> Void
    let onFocus: () -> Void

    @State private var isHovering = false

    var body: some View {
        HStack(spacing: 6) {
            RoundedRectangle(cornerRadius: 1.5)
                .fill(categoryColor)
                .frame(width: 3, height: 18)

            Button(action: onToggleCheck) {
                Image(systemName: isSelected ? "checkmark.square.fill" : "square")
                    .font(.system(size: 13))
                    .foregroundStyle(isSelected ? SemanticTokens.interactiveAccent : SemanticTokens.secondaryText)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(isSelected ? "已勾选" : "未勾选") \(item.tableName) \(item.summary)")

            Button(action: onFocus) {
                HStack(spacing: 6) {
                    Text(categorySymbol)
                        .font(.system(size: 12, weight: .bold, design: .monospaced))
                        .foregroundStyle(categoryColor)
                        .frame(width: 12)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(item.summary)
                            .font(.system(size: 11.5))
                            .foregroundStyle(SemanticTokens.primaryText)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        if item.isMetadataOnly {
                            Text("仅元数据")
                                .font(.system(size: 9.5))
                                .foregroundStyle(SemanticTokens.secondaryText)
                        }
                    }
                    Spacer(minLength: 4)
                    riskBadge
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(
                AccessibilityHelpers.schemaCompareDiffRowDescription(
                    tableName: item.tableName,
                    category: item.category,
                    summary: item.summary,
                    riskLevel: item.riskLevel,
                    isSelected: isSelected
                )
            )
            .accessibilityAction(named: isSelected ? "取消勾选" : "勾选纳入脚本", onToggleCheck)
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 5)
        .background(rowBackground, in: RoundedRectangle(cornerRadius: 6))
        .overlay(
            RoundedRectangle(cornerRadius: 6)
                .strokeBorder(isActive ? SemanticTokens.selectionTintBorder : .clear, lineWidth: 1)
        )
        .onHover { isHovering = $0 }
        .help("\(item.tableKey) · \(item.summary)")
    }

    private var rowBackground: Color {
        if isActive {
            return SemanticTokens.selectionTintFill
        }
        if isHovering {
            return SemanticTokens.elevatedCardHoverSurface
        }
        return isSelected ? rowTintSurface.opacity(0.45) : .clear
    }

    private var categorySymbol: String {
        switch item.category {
        case .addition: "+"
        case .modification: "•"
        case .deletion: "−"
        }
    }

    private var categoryColor: Color {
        switch item.category {
        case .addition: SemanticTokens.successAccent
        case .modification: SemanticTokens.interactiveAccent
        case .deletion: SemanticTokens.dangerAccent
        }
    }

    private var rowTintSurface: Color {
        switch item.category {
        case .addition: SemanticTokens.diffAddedSurface
        case .modification: SemanticTokens.diffModifiedSurface
        case .deletion: SemanticTokens.diffRemovedSurface
        }
    }

    private var riskTitle: String {
        switch item.riskLevel {
        case .low: "低"
        case .medium: "中"
        case .high: "高"
        }
    }

    private var riskBadge: some View {
        let color: Color = switch item.riskLevel {
        case .low: SemanticTokens.successAccent
        case .medium: SemanticTokens.warningAccent
        case .high: SemanticTokens.dangerAccent
        }
        return Text(riskTitle)
            .font(.system(size: 10, weight: .semibold))
            .foregroundStyle(color)
            .padding(.horizontal, 5)
            .padding(.vertical, 1)
            .background(SemanticTokens.neutralChipSurface, in: Capsule())
    }
}
