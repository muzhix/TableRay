import SwiftUI

/// Shared 20pt flat semantic pill buttons used across `数据`, `结构`, and `索引` bottom footers
/// (`docs/schema-views-unification-redesign.md §5.2`).
struct TableFooterAddButton: View {
    let title: String
    let compactIconOnly: Bool
    let helpText: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 3) {
                Image(systemName: "plus")
                    .font(.system(size: 10.5, weight: .semibold))
                if !compactIconOnly {
                    Text(title)
                        .font(SemanticTokens.footerLabelFont)
                }
            }
            .padding(.horizontal, compactIconOnly ? 6 : 7)
            .frame(height: 20)
            .foregroundStyle(SemanticTokens.successAccent)
            .background(
                SemanticTokens.footerActionTintFill(.systemGreen),
                in: RoundedRectangle(cornerRadius: 4)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 4)
                    .strokeBorder(SemanticTokens.footerActionTintBorder(.systemGreen), lineWidth: 0.5)
            )
        }
        .buttonStyle(.plain)
        .help(helpText)
    }
}

struct TableFooterDeleteButton: View {
    let isEnabled: Bool
    let helpText: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: "minus")
                .font(.system(size: 10.5, weight: .semibold))
                .frame(width: 22, height: 20)
                .foregroundStyle(isEnabled ? SemanticTokens.dangerAccent : SemanticTokens.tertiaryText)
                .background(
                    isEnabled ? SemanticTokens.footerActionTintFill(.systemRed) : Color.clear,
                    in: RoundedRectangle(cornerRadius: 4)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 4)
                        .strokeBorder(
                            isEnabled ? SemanticTokens.footerActionTintBorder(.systemRed) : Color.clear,
                            lineWidth: 0.5
                        )
                )
        }
        .buttonStyle(.plain)
        .disabled(!isEnabled)
        .help(helpText)
    }
}

struct TableFooterUndoButton: View {
    let isEnabled: Bool
    let isCompact: Bool
    let helpText: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 3) {
                Image(systemName: "arrow.uturn.backward")
                    .font(.system(size: 10.5))
                if !isCompact {
                    Text("撤销")
                        .font(SemanticTokens.footerLabelFont)
                }
            }
            .padding(.horizontal, 6)
            .frame(height: 20)
            .foregroundStyle(isEnabled ? SemanticTokens.primaryText : SemanticTokens.tertiaryText)
        }
        .buttonStyle(.plain)
        .disabled(!isEnabled)
        .help(helpText)
    }
}

struct TableFooterDiscardButton: View {
    let changeCount: Int
    let summaryText: String
    let isDisabled: Bool
    let isCompact: Bool
    let helpText: String
    let onConfirmDiscard: () -> Void

    @State private var isConfirmPresented = false

    var body: some View {
        Button {
            if changeCount >= 2 {
                isConfirmPresented = true
            } else {
                onConfirmDiscard()
            }
        } label: {
            HStack(spacing: 3) {
                Image(systemName: "xmark.circle")
                    .font(.system(size: 10.5))
                if !isCompact {
                    Text("放弃")
                        .font(SemanticTokens.footerLabelFont)
                }
            }
            .padding(.horizontal, 6)
            .frame(height: 20)
            .foregroundStyle(SemanticTokens.dangerAccent)
            .background(
                SemanticTokens.footerActionTintFill(.systemRed),
                in: RoundedRectangle(cornerRadius: 4)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 4)
                    .strokeBorder(SemanticTokens.footerActionTintBorder(.systemRed), lineWidth: 0.5)
            )
        }
        .buttonStyle(.plain)
        .disabled(isDisabled)
        .popover(isPresented: $isConfirmPresented, arrowEdge: .top) {
            confirmPopover
        }
        .help(helpText)
    }

    private var confirmPopover: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("放弃全部本地暂存修改？")
                .font(.callout.weight(.semibold))
            Text(summaryText)
                .font(.caption)
                .foregroundStyle(SemanticTokens.secondaryText)
            HStack {
                Spacer()
                Button("取消") { isConfirmPresented = false }
                    .controlSize(.small)
                Button("确认放弃", role: .destructive) {
                    isConfirmPresented = false
                    onConfirmDiscard()
                }
                .buttonStyle(.borderedProminent)
                .tint(SemanticTokens.dangerAccent)
                .controlSize(.small)
            }
        }
        .padding(10)
        .frame(width: 260)
    }
}

struct TableFooterPreviewButton: View {
    let title: String
    let iconName: String
    let isOpen: Bool
    let helpText: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 3) {
                Image(systemName: iconName)
                    .font(.system(size: 10.5))
                Text(title)
                    .font(SemanticTokens.footerLabelFont)
            }
            .padding(.horizontal, 7)
            .frame(height: 20)
            .foregroundStyle(isOpen ? SemanticTokens.onAccentForeground : SemanticTokens.interactiveAccent)
            .background(
                isOpen
                    ? SemanticTokens.interactiveAccent
                    : SemanticTokens.footerActionTintFill(.controlAccentColor),
                in: RoundedRectangle(cornerRadius: 4)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 4)
                    .strokeBorder(
                        isOpen ? Color.clear : SemanticTokens.footerActionTintBorder(.controlAccentColor),
                        lineWidth: 0.5
                    )
            )
        }
        .buttonStyle(.plain)
        .help(helpText)
    }
}

enum TableFooterActionTone {
    case success
    case warning
    case danger

    var background: Color {
        switch self {
        case .success: SemanticTokens.solidSuccessBackground
        case .warning: SemanticTokens.solidWarningBackground
        case .danger: SemanticTokens.solidDangerBackground
        }
    }

    var foreground: Color {
        switch self {
        case .success: SemanticTokens.solidSuccessForeground
        case .warning: SemanticTokens.solidWarningForeground
        case .danger: SemanticTokens.solidDangerForeground
        }
    }
}

struct TableFooterPrimaryActionButton: View {
    let title: String
    let iconName: String
    let tone: TableFooterActionTone
    let isBusy: Bool
    let busyTitle: String
    let helpText: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 4) {
                if isBusy {
                    ProgressView()
                        .controlSize(.mini)
                        .scaleEffect(0.75)
                    Text(busyTitle)
                        .font(.system(size: 11, weight: .semibold))
                } else {
                    Image(systemName: iconName)
                        .font(.system(size: 10.5, weight: .semibold))
                    Text(title)
                        .font(.system(size: 11, weight: .semibold))
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, 8)
            .frame(height: 21)
            .foregroundStyle(tone.foreground)
            .background(tone.background, in: RoundedRectangle(cornerRadius: 4))
        }
        .buttonStyle(.plain)
        .disabled(isBusy)
        .help(helpText)
    }
}
