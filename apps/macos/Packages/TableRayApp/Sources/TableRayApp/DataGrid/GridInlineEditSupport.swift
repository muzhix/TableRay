import AppKit

/// Pure helper & active session state for inline cell editing inside `NSTableView` (`ADR-0009`).
public enum GridInlineEditHelper {
    /// Returns true if a column's SQL dialect type is textual (where clearing text means `""`).
    public static func isTextualDialectType(_ dialectType: String) -> Bool {
        let lower = dialectType.lowercased()
        let textKeywords = ["char", "text", "clob", "json", "xml", "enum", "set", "uuid", "citext", "string"]
        return textKeywords.contains { lower.contains($0) }
    }

    /// Determines whether a cell should use lightweight inline editing vs. full `CellEditSheet`.
    public static func canInlineEdit(
        columnInfo: AppColumnEditInfo,
        isInsertRow: Bool,
        currentValue: AppTypedValue?
    ) -> Bool {
        if columnInfo.isGenerated {
            return false
        }
        let allowed = isInsertRow
            ? (columnInfo.isPrimaryKey || columnInfo.editMode.allowsInlineTextEdit)
            : columnInfo.editMode.allowsInlineTextEdit
        guard allowed else { return false }

        guard let val = currentValue else { return true }
        switch val {
        case .unloaded, .blob, .unknown:
            return false
        case .null, .emptyString, .dbDefault, .int64, .uint64, .decimal, .temporal:
            return true
        case let .text(str):
            return !str.contains("\n") && str.count <= 200
        }
    }

    /// Computes the initial editable string and placeholder when entering inline edit mode.
    public static func initialEditorState(
        for value: AppTypedValue?,
        columnInfo: AppColumnEditInfo
    ) -> (text: String, placeholder: String) {
        guard let value else {
            return ("", "必填")
        }
        switch value {
        case .null:
            return ("", "NULL")
        case .dbDefault:
            return ("", "DEFAULT")
        case .emptyString:
            return ("", "空字符串")
        default:
            let raw = TypedValueFormatter.exactRawString(for: value)
            let placeholder = columnInfo.meta.nullable ? "NULL" : ""
            return (raw, placeholder)
        }
    }

    /// Resolves committed text into an optional `AppTypedValue` while strictly preserving sentinels
    /// when `didModify == false` and preventing invalid `.emptyString` on numeric/temporal columns.
    public static func resolveCommittedValue(
        text: String,
        didModify: Bool,
        isInsertRow: Bool,
        columnInfo: AppColumnEditInfo,
        originalValue: AppTypedValue?
    ) -> (changed: Bool, value: AppTypedValue?) {
        guard didModify else {
            return (false, originalValue)
        }
        if text.isEmpty {
            if isTextualDialectType(columnInfo.meta.dialectType) {
                return (true, .emptyString)
            }
            if isInsertRow {
                return (true, TableEditDraft.defaultInitialInsertValue(for: columnInfo))
            }
            if columnInfo.meta.nullable, columnInfo.editMode.allowsSettingNull {
                return (true, .null)
            }
            return (false, originalValue)
        }
        let parsed = TablePasteAnalyzer.parseInputText(text, for: columnInfo)
        return (true, parsed)
    }
}

/// Active inline editing session tracked by `GridTableViewRepresentable.Coordinator`.
@MainActor
final class InlineEditSession {
    let gridRow: Int
    let columnOrdinal: Int
    let isInsertRow: Bool
    let columnInfo: AppColumnEditInfo
    let originalValue: AppTypedValue?
    weak var cellView: TableRayGridCellView?
    var didModify: Bool
    var isFinalized = false

    init(
        gridRow: Int,
        columnOrdinal: Int,
        isInsertRow: Bool,
        columnInfo: AppColumnEditInfo,
        originalValue: AppTypedValue?,
        cellView: TableRayGridCellView,
        didModify: Bool = false
    ) {
        self.gridRow = gridRow
        self.columnOrdinal = columnOrdinal
        self.isInsertRow = isInsertRow
        self.columnInfo = columnInfo
        self.originalValue = originalValue
        self.cellView = cellView
        self.didModify = didModify
    }
}
