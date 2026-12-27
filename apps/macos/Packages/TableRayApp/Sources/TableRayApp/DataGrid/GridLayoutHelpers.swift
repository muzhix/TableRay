import AppKit
import Foundation

/// Pure, unit-testable layout, sorting, and serialization helpers for `GridTableViewRepresentable`
/// (`docs/workspace-ui-redesign.md §4.5`).
public enum GridColumnLayoutHelper {
    public static let rowNumberColumnIdentifier = NSUserInterfaceItemIdentifier("__tableray_row_number__")

    /// Cycles column-header sort cleanly: none/other -> ascending -> descending -> default PK order.
    public static func nextSortState(
        clickedColumn: String,
        currentSorts: [AppSortSpec]
    ) -> [AppSortSpec] {
        guard let existing = currentSorts.first, existing.columnName == clickedColumn else {
            return [AppSortSpec(columnName: clickedColumn, ascending: true)]
        }
        if existing.ascending {
            return [AppSortSpec(columnName: clickedColumn, ascending: false)]
        }
        return []
    }

    /// Computes width for the fixed left row-number gutter based on the highest visible 1-based row number.
    public static func rowNumberColumnWidth(pageOffset: UInt64, rowCount: Int) -> CGFloat {
        let maxNumber = pageOffset + UInt64(max(1, rowCount))
        let digits = String(maxNumber).count
        let raw = CGFloat(24 + digits * 8)
        return min(68, max(38, raw))
    }

    /// Estimates initial width for a data column from header text, dialect type, and up to 30 sample rows.
    /// Runs only on schema changes so `ADR-0009` 200-column scroll performance is completely unaffected.
    @MainActor
    public static func estimateInitialWidth(
        column: AppColumnMeta,
        sampleRows: [AppTypedRow],
        cellFont: NSFont,
        headerFont: NSFont
    ) -> CGFloat {
        let headerWidth = (column.name as NSString).size(withAttributes: [.font: headerFont]).width + 28
        let lowerType = column.dialectType.lowercased()
        let lowerName = column.name.lowercased()
        let isLongTextColumn = lowerType.contains("json")
            || lowerType.contains("text")
            || lowerName.contains("note")
            || lowerName.contains("path")
            || lowerName.contains("key")
            || lowerName.contains("url")
        let maxAllowed: CGFloat = isLongTextColumn ? 360 : 300
        let minAllowed: CGFloat = 76

        var maxSampleWidth: CGFloat = headerWidth
        let colOrdinal = Int(column.ordinal)
        for row in sampleRows.prefix(30) where colOrdinal < row.values.count {
            let display = TypedValueFormatter.gridDisplay(for: row.values[colOrdinal])
            let sample = String(display.text.prefix(64))
            let measured = (sample as NSString).size(withAttributes: [.font: cellFont]).width + 22
            if measured > maxSampleWidth {
                maxSampleWidth = measured
            }
        }
        return min(maxAllowed, max(minAllowed, ceil(maxSampleWidth)))
    }

    /// Serializes a single typed row into lossless pretty JSON string for context-menu copy.
    public static func rowAsPrettyJson(columns: [AppColumnMeta], row: AppTypedRow) -> String {
        var dict: [String: Any] = [:]
        for col in columns {
            let idx = Int(col.ordinal)
            let value = idx < row.values.count ? row.values[idx] : .null
            switch value {
            case .null:
                dict[col.name] = NSNull()
            case let .int64(intVal):
                dict[col.name] = intVal
            case let .uint64(uintVal):
                dict[col.name] = uintVal
            default:
                dict[col.name] = LosslessClipboardFormatter.rawCopyString(for: value)
            }
        }
        guard let data = try? JSONSerialization.data(
                  withJSONObject: dict,
                  options: [.prettyPrinted, .sortedKeys]
              ),
              let text = String(data: data, encoding: .utf8)
        else {
            return "{}"
        }
        return text
    }

    /// Honest pagination summary honoring `DESIGN.md §5.2` (never claims total row count when `hasNext` is true).
    public static func paginationSummary(
        pageOffset: UInt64,
        rowCount: Int,
        hasNext: Bool
    ) -> String {
        if rowCount == 0 {
            return pageOffset == 0 ? "0 行" : "本页 0 行（偏移 \(String(pageOffset))）"
        }
        let start = pageOffset + 1
        let end = pageOffset + UInt64(rowCount)
        let suffix = hasNext ? " · 有下一页" : "（已达末页）"
        return "第 \(String(start))–\(String(end)) 行\(suffix)"
    }
}
