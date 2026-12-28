import Foundation

/// Unified row identity inside `NSTableView` mapping existing DB rows and local staged insert rows.
public enum GridRowKind: Equatable, Sendable {
    /// Baseline row loaded from the database (`rows[index]`).
    case existing(Int)
    /// Local memory-only staged insert row (`editDraft.insertedRows[index]`).
    case inserted(Int)
}

/// Coordinate key for `O(1)` cell-level draft lookup inside `NSTableView` (`ADR-0009`).
public struct CellDraftKey: Hashable, Sendable {
    public let rowIndex: Int
    public let columnOrdinal: Int

    public init(rowIndex: Int, columnOrdinal: Int) {
        self.rowIndex = rowIndex
        self.columnOrdinal = columnOrdinal
    }
}

/// Visual tri-modal badge kind for a grid cell or row (`DESIGN.md §3.1`).
public enum DraftCellBadgeKind: Sendable, Equatable {
    case added
    case addedEdited
    case requiredMissing
    case modified
    case deleted
    case conflict

    public var symbolText: String {
        switch self {
        case .added, .addedEdited: "+"
        case .requiredMissing: "!"
        case .modified: "•"
        case .deleted: "−"
        case .conflict: "!"
        }
    }
}

/// Missing required cell location returned by pre-review validation on staged insert rows.
public struct MissingRequiredInsertCell: Sendable, Equatable {
    public let insertedIndex: Int
    public let clientRowKey: String
    public let column: AppColumnEditInfo
}

/// Result of duplicating a row into a staged insert draft.
public struct DuplicateRowResult: Sendable, Equatable {
    public let clientRowKey: String
    public let skippedUnloadedColumns: [String]
}

/// Local memory-only staged insert row.
/// Non-null columns without defaults start as `nil` in `cells` (rendered as `必填`) instead of `.emptyString`.
public struct InsertedRowDraft: Identifiable, Sendable, Equatable {
    public let clientRowKey: String
    public var cells: [UInt32: AppTypedValue]
    public var explicitlyEditedOrdinals: Set<UInt32>

    public var id: String { clientRowKey }

    public init(
        clientRowKey: String = "ins_\(UUID().uuidString.prefix(8))",
        cells: [UInt32: AppTypedValue] = [:],
        explicitlyEditedOrdinals: Set<UInt32> = []
    ) {
        self.clientRowKey = clientRowKey
        self.cells = cells
        self.explicitlyEditedOrdinals = explicitlyEditedOrdinals
    }
}

/// Immutable snapshot stored on the local `⌘Z` undo stack (never undoes committed DB writes).
public struct TableEditDraftSnapshot: Sendable, Equatable {
    public let updatedCells: [CellDraftKey: AppTypedValue]
    public let deletedRowIndices: Set<Int>
    public let insertedRows: [InsertedRowDraft]
}

/// In-memory staged `EditDraft` for a single table tab (`blueprint.md §6.1`).
public struct TableEditDraft: Sendable, Equatable {
    public var updatedCells: [CellDraftKey: AppTypedValue] = [:]
    public var deletedRowIndices: Set<Int> = []
    public var insertedRows: [InsertedRowDraft] = []
    public var conflictCells: Set<CellDraftKey> = []
    public var conflictDeletedRows: Set<Int> = []
    public var highlightedMissingCell: CellDraftKey?
    public private(set) var undoStack: [TableEditDraftSnapshot] = []

    public init() {}

    public var hasChanges: Bool {
        !updatedCells.isEmpty || !deletedRowIndices.isEmpty || !insertedRows.isEmpty
    }

    public var modifiedExistingRowIndices: Set<Int> {
        Set(updatedCells.keys.map(\.rowIndex)).union(deletedRowIndices)
    }

    public var updatedExistingRowCount: Int {
        Set(updatedCells.keys.map(\.rowIndex)).subtracting(deletedRowIndices).count
    }

    public var affectedRowCount: Int {
        modifiedExistingRowIndices.count + insertedRows.count
    }

    public var changedCellCount: Int {
        updatedCells.count
            + insertedRows.reduce(0) { $0 + $1.explicitlyEditedOrdinals.count }
    }

    public var canUndo: Bool {
        !undoStack.isEmpty
    }

    public var summaryText: String {
        var parts: [String] = []
        if !insertedRows.isEmpty {
            parts.append("新增 \(insertedRows.count) 行")
        }
        if updatedExistingRowCount > 0 {
            parts.append("修改 \(updatedExistingRowCount) 行")
        }
        if !deletedRowIndices.isEmpty {
            parts.append("删除 \(deletedRowIndices.count) 行")
        }
        if parts.isEmpty {
            return "无本地暂存修改"
        }
        let detail = changedCellCount > 0 ? "（\(changedCellCount) 字段）" : ""
        return "已暂存：\(parts.joined(separator: " · "))\(detail)，尚未写入"
    }

    public func rowKind(forGridRow gridRow: Int, existingRowCount: Int) -> GridRowKind? {
        guard gridRow >= 0 else { return nil }
        if gridRow < existingRowCount {
            return .existing(gridRow)
        }
        let insIdx = gridRow - existingRowCount
        guard insIdx >= 0, insIdx < insertedRows.count else { return nil }
        return .inserted(insIdx)
    }

    public func effectiveValue(
        rowIndex: Int,
        columnOrdinal: Int,
        baseline: AppTypedValue
    ) -> AppTypedValue {
        updatedCells[CellDraftKey(rowIndex: rowIndex, columnOrdinal: columnOrdinal)] ?? baseline
    }

    public func badge(rowIndex: Int, columnOrdinal: Int) -> DraftCellBadgeKind? {
        let key = CellDraftKey(rowIndex: rowIndex, columnOrdinal: columnOrdinal)
        if conflictCells.contains(key) || conflictDeletedRows.contains(rowIndex) {
            return .conflict
        }
        if deletedRowIndices.contains(rowIndex) {
            return .deleted
        }
        if updatedCells[key] != nil {
            return .modified
        }
        return nil
    }

    public mutating func setCellValue(
        rowIndex: Int,
        columnOrdinal: Int,
        newValue: AppTypedValue,
        baseline: AppTypedValue
    ) {
        pushUndoSnapshot()
        let key = CellDraftKey(rowIndex: rowIndex, columnOrdinal: columnOrdinal)
        conflictCells.remove(key)
        highlightedMissingCell = nil
        if newValue == baseline {
            updatedCells.removeValue(forKey: key)
        } else {
            updatedCells[key] = newValue
        }
    }

    public mutating func revertCell(rowIndex: Int, columnOrdinal: Int) {
        let key = CellDraftKey(rowIndex: rowIndex, columnOrdinal: columnOrdinal)
        guard updatedCells[key] != nil else { return }
        pushUndoSnapshot()
        updatedCells.removeValue(forKey: key)
        conflictCells.remove(key)
    }

    public mutating func toggleDeleteRow(_ rowIndex: Int) {
        pushUndoSnapshot()
        conflictDeletedRows.remove(rowIndex)
        if deletedRowIndices.contains(rowIndex) {
            deletedRowIndices.remove(rowIndex)
        } else {
            deletedRowIndices.insert(rowIndex)
        }
    }

    public mutating func undoLast() {
        guard let prev = undoStack.popLast() else { return }
        updatedCells = prev.updatedCells
        deletedRowIndices = prev.deletedRowIndices
        insertedRows = prev.insertedRows
        conflictCells.removeAll()
        conflictDeletedRows.removeAll()
        highlightedMissingCell = nil
    }

    public mutating func clearAll() {
        updatedCells.removeAll()
        deletedRowIndices.removeAll()
        insertedRows.removeAll()
        conflictCells.removeAll()
        conflictDeletedRows.removeAll()
        highlightedMissingCell = nil
        undoStack.removeAll()
    }

    mutating func pushUndoSnapshot() {
        undoStack.append(
            TableEditDraftSnapshot(
                updatedCells: updatedCells,
                deletedRowIndices: deletedRowIndices,
                insertedRows: insertedRows
            )
        )
        if undoStack.count > 100 {
            undoStack.removeFirst(undoStack.count - 100)
        }
    }
}
