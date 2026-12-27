import Foundation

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
    case modified
    case deleted
    case conflict

    public var symbolText: String {
        switch self {
        case .added: "+"
        case .modified: "•"
        case .deleted: "−"
        case .conflict: "!"
        }
    }
}

/// Local memory-only staged insert row.
public struct InsertedRowDraft: Identifiable, Sendable, Equatable {
    public let clientRowKey: String
    public var cells: [UInt32: AppTypedValue]

    public var id: String { clientRowKey }

    public init(clientRowKey: String = "ins_\(UUID().uuidString.prefix(8))", cells: [UInt32: AppTypedValue] = [:]) {
        self.clientRowKey = clientRowKey
        self.cells = cells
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
    public private(set) var undoStack: [TableEditDraftSnapshot] = []

    public init() {}

    public var hasChanges: Bool {
        !updatedCells.isEmpty || !deletedRowIndices.isEmpty || !insertedRows.isEmpty
    }

    public var modifiedExistingRowIndices: Set<Int> {
        Set(updatedCells.keys.map(\.rowIndex)).union(deletedRowIndices)
    }

    public var affectedRowCount: Int {
        modifiedExistingRowIndices.count + insertedRows.count
    }

    public var changedCellCount: Int {
        updatedCells.count
            + insertedRows.reduce(0) { $0 + $1.cells.count }
    }

    public var canUndo: Bool {
        !undoStack.isEmpty
    }

    public var summaryText: String {
        "已修改 \(affectedRowCount) 行（\(changedCellCount) 字段），尚未写入"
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

    @discardableResult
    public mutating func appendInsertedRow(columns: [AppColumnEditInfo]) -> String {
        pushUndoSnapshot()
        var initialCells: [UInt32: AppTypedValue] = [:]
        for col in columns {
            if col.isGenerated || col.hasDefault || col.isAutoIncrementOrIdentity {
                initialCells[col.meta.ordinal] = .dbDefault
            } else if col.meta.nullable {
                initialCells[col.meta.ordinal] = .null
            } else {
                initialCells[col.meta.ordinal] = .emptyString
            }
        }
        let draft = InsertedRowDraft(cells: initialCells)
        insertedRows.append(draft)
        return draft.clientRowKey
    }

    public mutating func updateInsertedCell(
        clientRowKey: String,
        columnOrdinal: UInt32,
        value: AppTypedValue
    ) {
        guard let idx = insertedRows.firstIndex(where: { $0.clientRowKey == clientRowKey }) else { return }
        pushUndoSnapshot()
        insertedRows[idx].cells[columnOrdinal] = value
    }

    public mutating func removeInsertedRow(clientRowKey: String) {
        guard let idx = insertedRows.firstIndex(where: { $0.clientRowKey == clientRowKey }) else { return }
        pushUndoSnapshot()
        insertedRows.remove(at: idx)
    }

    public mutating func undoLast() {
        guard let prev = undoStack.popLast() else { return }
        updatedCells = prev.updatedCells
        deletedRowIndices = prev.deletedRowIndices
        insertedRows = prev.insertedRows
        conflictCells.removeAll()
        conflictDeletedRows.removeAll()
    }

    public mutating func clearAll() {
        updatedCells.removeAll()
        deletedRowIndices.removeAll()
        insertedRows.removeAll()
        conflictCells.removeAll()
        conflictDeletedRows.removeAll()
        undoStack.removeAll()
    }

    private mutating func pushUndoSnapshot() {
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

public extension TableEditDraft {
    /// Converts staged memory edits into an `AppEditDraftSubmission` carrying all loaded
    /// non-generated baseline cells for ADR-0001 whole-row concurrency verification.
    func buildSubmission(
        target: AppObjectIdentity,
        capability: AppTableEditCapability,
        columns: [AppColumnMeta],
        rows: [AppTypedRow],
        loadedFullValues: [String: AppTypedValue]
    ) -> AppEditDraftSubmission {
        let ctx = SubmissionContext(
            target: target,
            capability: capability,
            columns: columns,
            rows: rows,
            loadedFullValues: loadedFullValues
        )
        return AppEditDraftSubmission(
            target: target,
            baseSchemaDigest: capability.schemaDigest,
            inserts: buildInsertDrafts(capability: capability),
            updates: buildUpdateDrafts(ctx: ctx),
            deletes: buildDeleteDrafts(ctx: ctx)
        )
    }

    private struct SubmissionContext {
        let target: AppObjectIdentity
        let capability: AppTableEditCapability
        let columns: [AppColumnMeta]
        let rows: [AppTypedRow]
        let loadedFullValues: [String: AppTypedValue]
        var generatedSet: Set<String> {
            Set(capability.columns.filter(\.isGenerated).map(\.meta.name))
        }
    }

    private func buildInsertDrafts(capability: AppTableEditCapability) -> [AppRowInsertDraft] {
        insertedRows.map { row in
            let named = capability.columns.compactMap { colInfo -> AppNamedTypedValue? in
                guard !colInfo.isGenerated else { return nil }
                return AppNamedTypedValue(
                    columnName: colInfo.meta.name,
                    value: row.cells[colInfo.meta.ordinal] ?? .dbDefault
                )
            }
            return AppRowInsertDraft(clientRowKey: row.clientRowKey, cells: named)
        }
    }

    private func buildUpdateDrafts(ctx: SubmissionContext) -> [AppRowUpdateDraft] {
        let colByOrdinal = Dictionary(uniqueKeysWithValues: ctx.columns.map { (Int($0.ordinal), $0) })
        let updatedRowIndices = Set(updatedCells.keys.map(\.rowIndex))
            .subtracting(deletedRowIndices)
            .sorted()
        return updatedRowIndices.compactMap { rowIdx in
            guard rowIdx >= 0, rowIdx < ctx.rows.count,
                  let rowId = buildRowIdentity(ctx: ctx, row: ctx.rows[rowIdx])
            else { return nil }
            let baselines = collectLoadedBaselineCells(ctx: ctx, rowIndex: rowIdx)
            let changed: [AppNamedTypedValue] = updatedCells
                .filter { $0.key.rowIndex == rowIdx }
                .sorted { $0.key.columnOrdinal < $1.key.columnOrdinal }
                .compactMap { entry in
                    guard let col = colByOrdinal[entry.key.columnOrdinal] else { return nil }
                    return AppNamedTypedValue(columnName: col.name, value: entry.value)
                }
            return AppRowUpdateDraft(
                rowIdentity: rowId,
                loadedOriginalCells: baselines,
                changedCells: changed
            )
        }
    }

    private func buildDeleteDrafts(ctx: SubmissionContext) -> [AppRowDeleteDraft] {
        deletedRowIndices.sorted().compactMap { rowIdx in
            guard rowIdx >= 0, rowIdx < ctx.rows.count,
                  let rowId = buildRowIdentity(ctx: ctx, row: ctx.rows[rowIdx])
            else { return nil }
            return AppRowDeleteDraft(
                rowIdentity: rowId,
                loadedOriginalCells: collectLoadedBaselineCells(ctx: ctx, rowIndex: rowIdx)
            )
        }
    }

    private func buildRowIdentity(ctx: SubmissionContext, row: AppTypedRow) -> AppRowIdentity? {
        guard !ctx.capability.primaryKeyColumns.isEmpty else { return nil }
        var pkValues: [AppNamedTypedValue] = []
        for pkName in ctx.capability.primaryKeyColumns {
            guard let col = ctx.columns.first(where: { $0.name == pkName }),
                  Int(col.ordinal) < row.values.count
            else { return nil }
            pkValues.append(AppNamedTypedValue(columnName: pkName, value: row.values[Int(col.ordinal)]))
        }
        return AppRowIdentity(target: ctx.target, pkValues: pkValues)
    }

    private func collectLoadedBaselineCells(ctx: SubmissionContext, rowIndex: Int) -> [AppNamedTypedValue] {
        let generated = ctx.generatedSet
        let row = ctx.rows[rowIndex]
        return ctx.columns.compactMap { col in
            guard !generated.contains(col.name) else { return nil }
            let cacheKey = "\(rowIndex):\(col.ordinal)"
            let raw = ctx.loadedFullValues[cacheKey]
                ?? (Int(col.ordinal) < row.values.count ? row.values[Int(col.ordinal)] : .null)
            return AppNamedTypedValue(columnName: col.name, value: raw)
        }
    }
}
