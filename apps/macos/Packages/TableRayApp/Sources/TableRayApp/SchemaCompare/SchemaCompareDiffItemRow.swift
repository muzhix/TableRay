import SwiftUI

/// Single diff row rendered inside a table group in `SchemaCompareDiffTreeView`.
struct SchemaCompareDiffItemRow: View {
    let item: AppSchemaDiffItem
    let isSelected: Bool
    let isActive: Bool
    let onToggleCheck: () -> Void
    let onFocus: () -> Void

    var body: some View {
        HStack(spacing: 6) {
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
                        .frame(width: 14)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(item.summary)
                            .font(.system(size: 11.5))
                            .foregroundStyle(SemanticTokens.primaryText)
                            .lineLimit(1)
                        if item.isMetadataOnly {
                            Text("仅元数据")
                                .font(.system(size: 9.5))
                                .foregroundStyle(SemanticTokens.secondaryText)
                        }
                    }
                    Spacer()
                    riskBadge
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 5)
        .background(
            isActive ? SemanticTokens.selectionTintFill : rowTintSurface,
            in: RoundedRectangle(cornerRadius: 6)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 6)
                .stroke(isActive ? SemanticTokens.selectionTintBorder : .clear, lineWidth: 1)
        )
        .accessibilityElement(children: .combine)
        .accessibilityLabel(
            "\(item.tableName) \(categoryTitle) \(item.summary)，风险 \(riskTitle)，\(isSelected ? "已勾选" : "未勾选")"
        )
    }

    private var categorySymbol: String {
        switch item.category {
        case .addition: "+"
        case .modification: "•"
        case .deletion: "−"
        }
    }

    private var categoryTitle: String {
        switch item.category {
        case .addition: "新增"
        case .modification: "修改"
        case .deletion: "删除"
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
