import Foundation

/// Single proposed cell edit produced by clipboard paste analysis.
public struct PlannedPasteCell: Sendable, Equatable {
    public let rowIndex: Int
    public let columnOrdinal: Int
    public let columnName: String
    public let value: AppTypedValue
}

/// Preview summary enforcing `blueprint.md §6.2`: never silently auto-adds rows or overwrites out-of-bounds/read-only
/// cells.
public struct PastePreviewAnalysis: Sendable, Equatable, Identifiable {
    public let id = UUID()
    public let plannedCells: [PlannedPasteCell]
    public let skippedReadOnlyCount: Int
    public let skippedReadOnlyColumns: [String]
    public let outOfBoundsRowCount: Int
    public let outOfBoundsColumnCount: Int

    public var requiresPreviewConfirmation: Bool {
        outOfBoundsRowCount > 0 || outOfBoundsColumnCount > 0 || skippedReadOnlyCount > 0
    }
}

/// Anchor & grid bounds context for pure TSV paste analysis.
public struct PasteGridContext: Sendable {
    public let anchorRow: Int
    public let anchorVisibleCol: Int
    public let visibleColumns: [AppColumnMeta]
    public let rowCount: Int
    public let existingRowCount: Int
    public let editCapability: AppTableEditCapability

    public init(
        anchorRow: Int,
        anchorVisibleCol: Int,
        visibleColumns: [AppColumnMeta],
        rowCount: Int,
        existingRowCount: Int? = nil,
        editCapability: AppTableEditCapability
    ) {
        self.anchorRow = anchorRow
        self.anchorVisibleCol = anchorVisibleCol
        self.visibleColumns = visibleColumns
        self.rowCount = rowCount
        self.existingRowCount = existingRowCount ?? rowCount
        self.editCapability = editCapability
    }
}

/// Pure TSV clipboard matrix analyzer for safe grid paste mapping.
public enum TablePasteAnalyzer {
    public static func analyze(
        tsvText: String,
        context: PasteGridContext
    ) -> PastePreviewAnalysis {
        let matrix = parseTsvMatrix(tsvText)
        let modeByName = Dictionary(
            uniqueKeysWithValues: context.editCapability.columns.map { ($0.meta.name, $0) }
        )
        var planned: [PlannedPasteCell] = []
        var skippedReadOnly = 0
        var skippedCols = Set<String>()
        var oobRows = 0
        var oobCols = 0

        for (rOffset, cells) in matrix.enumerated() {
            let targetRow = context.anchorRow + rOffset
            if targetRow >= context.rowCount {
                oobRows += 1
                continue
            }
            for (cOffset, rawText) in cells.enumerated() {
                let targetVisCol = context.anchorVisibleCol + cOffset
                if targetVisCol >= context.visibleColumns.count {
                    oobCols += 1
                    continue
                }
                let colMeta = context.visibleColumns[targetVisCol]
                guard let colInfo = modeByName[colMeta.name] else { continue }
                let typed = parseInputText(rawText, for: colInfo)
                let isInsertRow = targetRow >= context.existingRowCount
                if !isValuePermitted(typed, for: colInfo, isInsertRow: isInsertRow) {
                    skippedReadOnly += 1
                    skippedCols.insert(colMeta.name)
                    continue
                }
                planned.append(
                    PlannedPasteCell(
                        rowIndex: targetRow,
                        columnOrdinal: Int(colMeta.ordinal),
                        columnName: colMeta.name,
                        value: typed
                    )
                )
            }
        }

        return PastePreviewAnalysis(
            plannedCells: planned,
            skippedReadOnlyCount: skippedReadOnly,
            skippedReadOnlyColumns: skippedCols.sorted(),
            outOfBoundsRowCount: oobRows,
            outOfBoundsColumnCount: oobCols
        )
    }

    /// Parses user-entered text into a typed value preserving `EmptyString`, `Int64`/`UInt64`, and `Decimal`.
    public static func parseInputText(_ text: String, for colInfo: AppColumnEditInfo) -> AppTypedValue {
        if text.isEmpty {
            return .emptyString
        }
        let lower = colInfo.meta.dialectType.lowercased()
        let trimmed = text.trimmingCharacters(in: .whitespaces)
        if lower.contains("unsigned"), let uintVal = UInt64(trimmed) {
            return .uint64(uintVal)
        }
        if lower.contains("int") || lower == "serial" || lower == "bigserial", let intVal = Int64(trimmed) {
            return .int64(intVal)
        }
        if lower.contains("decimal") || lower.contains("numeric") {
            let scale = trimmed.split(separator: ".").dropFirst().first.map { UInt8(min($0.count, 30)) } ?? 0
            return .decimal(raw: trimmed, scale: scale)
        }
        return .text(text)
    }

    private static func parseTsvMatrix(_ tsvText: String) -> [[String]] {
        let normalized = tsvText
            .replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
        var lines = normalized.components(separatedBy: "\n")
        if lines.last == "", lines.count > 1 {
            lines.removeLast()
        }
        return lines.map { $0.components(separatedBy: "\t") }
    }

    private static func isValuePermitted(
        _ value: AppTypedValue,
        for colInfo: AppColumnEditInfo,
        isInsertRow: Bool
    ) -> Bool {
        if colInfo.isGenerated {
            return false
        }
        if isInsertRow, colInfo.isPrimaryKey {
            return true
        }
        switch colInfo.editMode {
        case .editable: return true
        case .nullOnlyWhenNullable: return value == .null && colInfo.meta.nullable
        case .readOnly: return false
        }
    }
}
