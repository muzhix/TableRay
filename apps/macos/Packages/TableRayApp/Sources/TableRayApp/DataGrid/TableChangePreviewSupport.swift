import AppKit
import SwiftUI

/// Display mode for the non-modal SQL preview drawer (`docs/row-commit-transaction-ux-design.md §3.3`).
public enum SqlPreviewRenderMode: String, CaseIterable, Identifiable, Sendable {
    case readableValues = "预览值"
    case parameterized = "参数化"

    public var id: String { rawValue }
}

/// Pure, unit-testable SQL preview formatter & dual-engine syntax highlighter for staged row changes.
/// SQL rendering itself is produced exclusively by Rust `DialectSyntax` (`RowChangePlan.previewSql` /
/// `readablePreviewSql`).
public enum RowChangeSqlPreviewFormatter {
    public static func renderSql(
        plan: AppRowChangePlan,
        mode: SqlPreviewRenderMode
    ) -> String {
        switch mode {
        case .parameterized:
            return plan.previewSql.joined(separator: "\n")
        case .readableValues:
            let statements = plan.readablePreviewSql.isEmpty ? plan.previewSql : plan.readablePreviewSql
            return statements.joined(separator: "\n")
        }
    }

    public static func highlightedSql(
        _ sql: String,
        engineKind: AppEngineKind,
        fontSize: CGFloat = 12
    ) -> AttributedString {
        let baseFont = NSFont.monospacedSystemFont(ofSize: fontSize, weight: .regular)
        let attr = NSMutableAttributedString(
            string: sql,
            attributes: [
                .font: baseFont,
                .foregroundColor: SemanticTokens.sqlPlainNSColor,
            ]
        )
        let tokenizer = DualDialectSqlTokenizer()
        let output = tokenizer.tokenize(text: sql, dialect: engineKind, viewportUTF16Range: nil)
        let totalLen = (sql as NSString).length
        for span in output.spans {
            let loc = span.utf16Location
            let len = span.utf16Length
            guard loc >= 0, len > 0, loc + len <= totalLen else { continue }
            let range = NSRange(location: loc, length: len)
            attr.addAttribute(.foregroundColor, value: SemanticTokens.sqlSyntaxNSColor(for: span.kind), range: range)
            if span.kind == .keyword {
                let boldFont = NSFont.monospacedSystemFont(ofSize: fontSize, weight: .semibold)
                attr.addAttribute(.font, value: boldFont, range: range)
            } else if span.kind == .unterminated {
                attr.addAttribute(.backgroundColor, value: SemanticTokens.sqlErrorBackgroundNSColor, range: range)
            }
        }
        return AttributedString(attr)
    }
}
