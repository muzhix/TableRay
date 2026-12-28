import SwiftUI

/// Collapsible single-row filter bar shown above `结构` / `索引` grids on `⌘F` or footer filter toggle.
struct TableSchemaFilterBar: View {
    @Binding var filterText: String
    let placeholder: String
    let onClose: () -> Void

    @FocusState private var isFocused: Bool

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.tertiaryText)

            TextField(placeholder, text: $filterText)
                .textFieldStyle(.plain)
                .font(.system(size: 12))
                .focused($isFocused)
                .onExitCommand(perform: onClose)

            if !filterText.isEmpty {
                Button {
                    filterText = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                }
                .buttonStyle(.plain)
                .help("清空过滤词")
            }

            Button(action: onClose) {
                Image(systemName: "xmark")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .help("关闭过滤栏 (Esc)")
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .frame(height: 30)
        .background(SemanticTokens.subtleSurface)
        .onAppear {
            isFocused = true
        }
    }
}
