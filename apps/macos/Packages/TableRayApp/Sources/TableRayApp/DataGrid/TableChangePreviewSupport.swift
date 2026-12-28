import AppKit
import SwiftUI

/// Display mode for the non-modal SQL preview drawer (`docs/row-commit-transaction-ux-design.md §3.3`).
public enum SqlPreviewRenderMode: String, CaseIterable, Identifiable, Sendable {
    case readableValues = "预览值"
    case parameterized = "参数化"

    public var id: String { rawValue }
}

/// Pure, unit-testable SQL preview formatter & dual-dialect syntax highlighter for staged row changes.
public enum RowChangeSqlPreviewFormatter {
    public static func renderSql(
        plan: AppRowChangePlan,
        dialect: AppDialect,
        mode: SqlPreviewRenderMode
    ) -> String {
        switch mode {
        case .parameterized:
            plan.previewSql.joined(separator: "\n")
        case .readableValues:
            plan.steps
                .map { formatReadableStep($0, target: plan.target, dialect: dialect) }
                .joined(separator: "\n")
        }
    }

    public static func highlightedSql(
        _ sql: String,
        dialect: AppDialect,
        fontSize: CGFloat = 12
    ) -> AttributedString {
        let baseFont = NSFont.monospacedSystemFont(ofSize: fontSize, weight: .regular)
        let attr = NSMutableAttributedString(
            string: sql,
            attributes: [
                .font: baseFont,
                .foregroundColor: NSColor.labelColor,
            ]
        )
        let tokenizer = DualDialectSqlTokenizer()
        let output = tokenizer.tokenize(text: sql, dialect: dialect, viewportUTF16Range: nil)
        let totalLen = (sql as NSString).length
        for span in output.spans {
            let loc = span.utf16Location
            let len = span.utf16Length
            guard loc >= 0, len > 0, loc + len <= totalLen else { continue }
            let range = NSRange(location: loc, length: len)
            attr.addAttribute(.foregroundColor, value: color(for: span.kind), range: range)
            if span.kind == .keyword {
                let boldFont = NSFont.monospacedSystemFont(ofSize: fontSize, weight: .semibold)
                attr.addAttribute(.font, value: boldFont, range: range)
            }
        }
        return AttributedString(attr)
    }

    private static func color(for kind: SqlHighlightKind) -> NSColor {
        switch kind {
        case .keyword: .systemBlue
        case .string, .dollarString: .systemGreen
        case .identifier: .labelColor
        case .comment: .secondaryLabelColor
        case .number: .systemPurple
        case .unterminated: .systemRed
        }
    }

    private static func formatReadableStep(
        _ step: AppRowPlanStep,
        target: AppObjectIdentity,
        dialect: AppDialect
    ) -> String {
        let tableRef = qualifiedTable(dialect: dialect, target: target)
        switch step {
        case let .insert(draft):
            return formatInsert(draft, tableRef: tableRef, dialect: dialect)
        case let .update(draft):
            let sets = formatAssignments(draft.changedCells, dialect: dialect, separator: ", ")
            let wheres = formatAssignments(draft.rowIdentity.pkValues, dialect: dialect, separator: " AND ")
            return "UPDATE \(tableRef) SET \(sets) WHERE \(wheres);"
        case let .delete(draft):
            let wheres = formatAssignments(draft.rowIdentity.pkValues, dialect: dialect, separator: " AND ")
            return "DELETE FROM \(tableRef) WHERE \(wheres);"
        }
    }

    private static func formatInsert(
        _ draft: AppRowInsertDraft,
        tableRef: String,
        dialect: AppDialect
    ) -> String {
        let nonDefault = draft.cells.filter {
            if case .dbDefault = $0.value { return false }
            return true
        }
        if nonDefault.isEmpty {
            return dialect == .mysql84
                ? "INSERT INTO \(tableRef) () VALUES ();"
                : "INSERT INTO \(tableRef) DEFAULT VALUES;"
        }
        let cols = nonDefault
            .map { quoteIdent(dialect: dialect, name: $0.columnName) }
            .joined(separator: ", ")
        let vals = nonDefault
            .map { formatLiteral($0.value, dialect: dialect) }
            .joined(separator: ", ")
        return "INSERT INTO \(tableRef) (\(cols)) VALUES (\(vals));"
    }

    private static func formatAssignments(
        _ items: [AppNamedTypedValue],
        dialect: AppDialect,
        separator: String
    ) -> String {
        items
            .map { item in
                let col = quoteIdent(dialect: dialect, name: item.columnName)
                let val = formatLiteral(item.value, dialect: dialect)
                return "\(col) = \(val)"
            }
            .joined(separator: separator)
    }

    private static func quoteIdent(dialect: AppDialect, name: String) -> String {
        switch dialect {
        case .mysql84:
            "`\(name.replacingOccurrences(of: "`", with: "``"))`"
        case .postgres17:
            "\"\(name.replacingOccurrences(of: "\"", with: "\"\""))\""
        }
    }

    private static func qualifiedTable(dialect: AppDialect, target: AppObjectIdentity) -> String {
        switch dialect {
        case .mysql84:
            let dbIdent = quoteIdent(dialect: dialect, name: target.database)
            let tblIdent = quoteIdent(dialect: dialect, name: target.objectName)
            return "\(dbIdent).\(tblIdent)"
        case .postgres17:
            let schemaName = (target.schema?.isEmpty == false) ? target.schema! : "public"
            let schemaIdent = quoteIdent(dialect: dialect, name: schemaName)
            let tblIdent = quoteIdent(dialect: dialect, name: target.objectName)
            return "\(schemaIdent).\(tblIdent)"
        }
    }

    private static func formatLiteral(_ value: AppTypedValue, dialect: AppDialect) -> String {
        switch value {
        case .null: "NULL"
        case .emptyString: "''"
        case .dbDefault: "DEFAULT"
        case let .int64(val): String(val)
        case let .uint64(val): String(val)
        case let .decimal(raw, _): raw
        case let .text(str): quoteString(str)
        case let .temporal(raw, _, _): quoteString(raw)
        default: formatRichLiteral(value, dialect: dialect)
        }
    }

    private static func formatRichLiteral(_ value: AppTypedValue, dialect: AppDialect) -> String {
        switch value {
        case let .blob(bytes, _):
            let hex = bytes.map { String(format: "%02x", $0) }.joined()
            return dialect == .mysql84 ? "X'\(hex)'" : "'\\x\(hex)'::bytea"
        case let .unknown(rawBytes, _):
            let hex = rawBytes.map { String(format: "%02x", $0) }.joined()
            return "/* unknown 0x\(hex) */"
        case let .unloaded(byteLen, _):
            return "/* unloaded \(byteLen) B */"
        default:
            return "NULL"
        }
    }

    private static func quoteString(_ text: String) -> String {
        "'\(text.replacingOccurrences(of: "'", with: "''"))'"
    }
}
