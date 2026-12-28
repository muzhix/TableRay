import Foundation

/// Insert-row staging, duplication, pre-review validation, and `AppEditDraftSubmission` builder
/// for `TableEditDraft`.
public extension TableEditDraft {
    /// Appends a new staged insert row with honest column defaults:
    /// - generated / auto-increment / hasDefault → `.dbDefault`
    /// - nullable without default → `.null`
    /// - NOT NULL without default → `nil` (rendered as `必填` until user enters a value)
    @discardableResult
    mutating func appendInsertedRow(columns: [AppColumnEditInfo]) -> String {
        pushUndoSnapshot()
        highlightedMissingCell = nil
        var initialCells: [UInt32: AppTypedValue] = [:]
        for col in columns {
            if let initial = Self.defaultInitialInsertValue(for: col) {
                initialCells[col.meta.ordinal] = initial
            }
        }
        let draft = InsertedRowDraft(cells: initialCells)
        insertedRows.append(draft)
        return draft.clientRowKey
    }

    /// Duplicates an existing database row into a new staged insert row, resetting generated,
    /// auto-increment, and unloaded columns safely.
    @discardableResult
    mutating func duplicateExistingRow(
        _ row: AppTypedRow,
        columns: [AppColumnMeta],
        capability: AppTableEditCapability
    ) -> DuplicateRowResult {
        pushUndoSnapshot()
        highlightedMissingCell = nil
        var cells: [UInt32: AppTypedValue] = [:]
        var edited: Set<UInt32> = []
        var skippedUnloaded: [String] = []
        let infoByOrdinal = Dictionary(uniqueKeysWithValues: capability.columns.map { ($0.meta.ordinal, $0) })

        for col in columns {
            guard let colInfo = infoByOrdinal[col.ordinal] else { continue }
            if colInfo.isGenerated || colInfo.isAutoIncrementOrIdentity {
                cells[col.ordinal] = .dbDefault
                continue
            }
            let raw = Int(col.ordinal) < row.values.count ? row.values[Int(col.ordinal)] : .null
            if raw.isUnloaded {
                skippedUnloaded.append(col.name)
                if let fallback = Self.defaultInitialInsertValue(for: colInfo) {
                    cells[col.ordinal] = fallback
                }
            } else {
                cells[col.ordinal] = raw
                edited.insert(col.ordinal)
            }
        }
        let draft = InsertedRowDraft(cells: cells, explicitlyEditedOrdinals: edited)
        insertedRows.append(draft)
        return DuplicateRowResult(clientRowKey: draft.clientRowKey, skippedUnloadedColumns: skippedUnloaded)
    }

    /// Duplicates an existing staged insert row into a new staged insert row.
    @discardableResult
    mutating func duplicateInsertedRow(
        at insertedIndex: Int,
        capability: AppTableEditCapability
    ) -> String? {
        guard insertedIndex >= 0, insertedIndex < insertedRows.count else { return nil }
        pushUndoSnapshot()
        highlightedMissingCell = nil
        let source = insertedRows[insertedIndex]
        var cells = source.cells
        var edited = source.explicitlyEditedOrdinals
        for colInfo in capability.columns where colInfo.isGenerated || colInfo.isAutoIncrementOrIdentity {
            cells[colInfo.meta.ordinal] = .dbDefault
            edited.remove(colInfo.meta.ordinal)
        }
        let draft = InsertedRowDraft(cells: cells, explicitlyEditedOrdinals: edited)
        insertedRows.append(draft)
        return draft.clientRowKey
    }

    mutating func updateInsertedCell(
        clientRowKey: String,
        columnOrdinal: UInt32,
        value: AppTypedValue
    ) {
        guard let idx = insertedRows.firstIndex(where: { $0.clientRowKey == clientRowKey }) else { return }
        pushUndoSnapshot()
        highlightedMissingCell = nil
        insertedRows[idx].cells[columnOrdinal] = value
        insertedRows[idx].explicitlyEditedOrdinals.insert(columnOrdinal)
    }

    mutating func revertInsertedCell(
        clientRowKey: String,
        columnInfo: AppColumnEditInfo
    ) {
        guard let idx = insertedRows.firstIndex(where: { $0.clientRowKey == clientRowKey }) else { return }
        pushUndoSnapshot()
        highlightedMissingCell = nil
        let ordinal = columnInfo.meta.ordinal
        if let initial = Self.defaultInitialInsertValue(for: columnInfo) {
            insertedRows[idx].cells[ordinal] = initial
        } else {
            insertedRows[idx].cells.removeValue(forKey: ordinal)
        }
        insertedRows[idx].explicitlyEditedOrdinals.remove(ordinal)
    }

    mutating func removeInsertedRow(clientRowKey: String) {
        guard let idx = insertedRows.firstIndex(where: { $0.clientRowKey == clientRowKey }) else { return }
        pushUndoSnapshot()
        highlightedMissingCell = nil
        insertedRows.remove(at: idx)
    }

    /// Returns all required (NOT NULL, no default, non-generated, non-auto-increment) cells
    /// that have not yet been filled on staged insert rows.
    func missingRequiredCells(capability: AppTableEditCapability) -> [MissingRequiredInsertCell] {
        var missing: [MissingRequiredInsertCell] = []
        let requiredCols = capability.columns.filter { Self.isRequiredWithoutDefault($0) }
        guard !requiredCols.isEmpty else { return [] }
        for (idx, row) in insertedRows.enumerated() {
            for col in requiredCols where row.cells[col.meta.ordinal] == nil {
                missing.append(
                    MissingRequiredInsertCell(
                        insertedIndex: idx,
                        clientRowKey: row.clientRowKey,
                        column: col
                    )
                )
            }
        }
        return missing
    }

    /// Picks the best initial visible column to focus immediately after appending a new insert row.
    static func preferredInsertFocusColumnOrdinal(
        visibleColumns: [AppColumnMeta],
        capability: AppTableEditCapability?
    ) -> Int {
        guard !visibleColumns.isEmpty else { return 0 }
        guard let capability else { return Int(visibleColumns[0].ordinal) }
        let infoByOrdinal = Dictionary(uniqueKeysWithValues: capability.columns.map { ($0.meta.ordinal, $0) })

        if let preferred = visibleColumns.first(where: { col in
            guard let info = infoByOrdinal[col.ordinal] else { return false }
            return !info.isGenerated && !info.isAutoIncrementOrIdentity && !info.hasDefault
        }) {
            return Int(preferred.ordinal)
        }
        if let fallback = visibleColumns.first(where: { col in
            guard let info = infoByOrdinal[col.ordinal] else { return false }
            return !info.isGenerated && !info.isAutoIncrementOrIdentity
        }) {
            return Int(fallback.ordinal)
        }
        return Int(visibleColumns[0].ordinal)
    }

    static func defaultInitialInsertValue(for col: AppColumnEditInfo) -> AppTypedValue? {
        if col.isGenerated || col.hasDefault || col.isAutoIncrementOrIdentity {
            return .dbDefault
        }
        if col.meta.nullable {
            return .null
        }
        return nil
    }

    static func isRequiredWithoutDefault(_ col: AppColumnEditInfo) -> Bool {
        !col.isGenerated && !col.hasDefault && !col.isAutoIncrementOrIdentity && !col.meta.nullable
    }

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
