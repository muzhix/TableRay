import SwiftUI

/// Bordered monospaced preview box with crisp Light/Dark surface contrast and top-leading alignment.
public struct AppCodePreviewBox: View {
    public let text: String
    public let minHeight: CGFloat
    public let maxHeight: CGFloat

    public init(text: String, minHeight: CGFloat = 78, maxHeight: CGFloat = 118) {
        self.text = text
        self.minHeight = minHeight
        self.maxHeight = maxHeight
    }

    var displayText: String {
        var trimmed = text
        while trimmed.last?.isNewline == true {
            trimmed.removeLast()
        }
        return trimmed
    }

    var resolvedHeight: CGFloat {
        let lineCount = max(
            1,
            displayText.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline).count
        )
        let estimated = CGFloat(lineCount) * 17 + 18
        return min(maxHeight, max(minHeight, estimated))
    }

    public var body: some View {
        GeometryReader { proxy in
            ScrollView([.vertical, .horizontal]) {
                Text(verbatim: displayText)
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(SemanticTokens.primaryText)
                    .multilineTextAlignment(.leading)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: true, vertical: true)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
                    .frame(
                        minWidth: proxy.size.width,
                        minHeight: proxy.size.height,
                        alignment: .topLeading
                    )
            }
            .defaultScrollAnchor(.topLeading)
        }
        .frame(height: resolvedHeight)
        .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 7))
        .clipShape(RoundedRectangle(cornerRadius: 7))
        .overlay(
            RoundedRectangle(cornerRadius: 7)
                .strokeBorder(SemanticTokens.separator.opacity(0.75), lineWidth: 0.75)
        )
    }
}
