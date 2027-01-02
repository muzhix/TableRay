import Foundation

/// Pure, unit-testable helpers for parsing default values and mutating `TableSchemaDraftState`
/// with accurate per-field diff flags (A6), MySQL attribute preservation (A7), and index reconciliation (A10).
public enum SchemaDraftHelpers {
    public static func parseDefaultValue(_ raw: String, dialect: AppEngineKind) -> AppColumnDefaultKind {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            return .none
        }
        let upper = trimmed.uppercased()
        if upper == "NULL" {
            return .null
        }
        let isWrappedExpr = trimmed.hasPrefix("(") && trimmed.hasSuffix(")")
        let isKnownFunc = upper == "CURRENT_TIMESTAMP"
            || upper.hasPrefix("CURRENT_TIMESTAMP(")
            || upper == "CURRENT_DATE"
            || upper == "NOW()"
            || upper.hasPrefix("GEN_RANDOM_UUID(")
            || upper.hasPrefix("UUID_GENERATE_")
            || upper.hasPrefix("NEXTVAL(")
        if isWrappedExpr || isKnownFunc || (dialect == .postgres && trimmed.contains("::")) {
            return .expression(trimmed)
        }
        return .literal(trimmed)
    }

    public static func editableDefaultText(for defaultValue: AppColumnDefaultKind) -> String {
        switch defaultValue {
        case .none: ""
        case .null: "NULL"
        case let .literal(val): val
        case let .expression(expr): expr
        }
    }

    /// Updates or inserts an `AppDraftAlterColumn` against its original `AppColumnSchemaSpec`,
    /// recomputing diff flags (A6), preserving MySQL attributes (A7), and removing no-op entries.
    public static func applyColumnAlter(
        in draft: inout TableSchemaDraftState,
        original: AppColumnSchemaSpec,
        mutate: (inout AppDraftAlterColumn) -> Void
    ) {
        var alter: AppDraftAlterColumn
        if let idx = draft.alterColumns.firstIndex(where: { $0.originalName == original.name }) {
            alter = draft.alterColumns[idx]
            mutate(&alter)
            alter.recomputeDiffFlags(against: original)
            if alter.matchesOriginal(original) {
                draft.alterColumns.remove(at: idx)
            } else {
                draft.alterColumns[idx] = alter
            }
        } else {
            alter = AppDraftAlterColumn.fromOriginal(original)
            mutate(&alter)
            alter.recomputeDiffFlags(against: original)
            if !alter.matchesOriginal(original) {
                draft.alterColumns.append(alter)
            }
        }
    }

    /// Toggles drop state for an existing column (cannot drop primary key), reconciling draft indexes (A10).
    @discardableResult
    public static func toggleDropColumn(
        in draft: inout TableSchemaDraftState,
        column: AppColumnSchemaSpec
    ) -> Bool {
        guard !column.isPrimaryKey else { return false }
        if draft.dropColumns.contains(column.name) {
            draft.dropColumns.removeAll { $0 == column.name }
        } else {
            draft.dropColumns.append(column.name)
            draft.alterColumns.removeAll { $0.originalName == column.name }
            draft.reconcileIndexesAfterRemovingColumn(named: column.name)
        }
        return true
    }

    /// Removes a newly added draft column and reconciles any draft indexes referencing it (A10).
    public static func removeAddedColumn(in draft: inout TableSchemaDraftState, id: UUID) {
        if let col = draft.addColumns.first(where: { $0.id == id }) {
            draft.addColumns.removeAll { $0.id == id }
            if !col.name.isEmpty {
                draft.reconcileIndexesAfterRemovingColumn(named: col.name)
            }
        }
    }

    /// Toggles drop state for an existing non-primary index.
    @discardableResult
    public static func toggleDropIndex(
        in draft: inout TableSchemaDraftState,
        index: AppIndexSchemaSpec
    ) -> Bool {
        guard index.kind != .primary else { return false }
        if draft.dropIndexes.contains(index.name) {
            draft.dropIndexes.removeAll { $0 == index.name }
        } else {
            draft.dropIndexes.append(index.name)
        }
        return true
    }

    /// Converts an existing non-primary index into a `drop + add` replacement pair for local editing.
    @discardableResult
    public static func beginReplacingExistingIndex(
        in draft: inout TableSchemaDraftState,
        index: AppIndexSchemaSpec
    ) -> UUID? {
        guard index.kind != .primary else { return nil }
        if !draft.dropIndexes.contains(index.name) {
            draft.dropIndexes.append(index.name)
        }
        let keyParts = index.keyParts.compactMap { part -> AppDraftIndexKeyPart? in
            guard let colName = part.columnName else { return nil }
            return AppDraftIndexKeyPart(
                columnName: colName,
                direction: part.direction,
                prefixLength: part.prefixLength
            )
        }
        let replacement = AppDraftAddIndex(
            name: index.name,
            kind: index.kind,
            method: index.method,
            keyParts: keyParts,
            comment: index.comment,
            concurrently: false
        )
        draft.addIndexes.append(replacement)
        return replacement.id
    }
}

/// Lightweight read-only cache-invalidation detector for hand-written DDL in SQL tabs.
/// Strictly used to refresh open table schema snapshots after successful SQL execution—NEVER for
/// permission or safety enforcement (`blueprint.md §4.2`).
public enum SqlDdlChangeDetector {
    public static func containsSchemaMutation(_ sql: String) -> Bool {
        let normalized = sql
            .replacingOccurrences(of: "\n", with: " ")
            .replacingOccurrences(of: "\t", with: " ")
            .uppercased()
            .split(whereSeparator: \.isWhitespace)
            .joined(separator: " ")
        let keywords = [
            "ALTER TABLE ",
            "CREATE TABLE ",
            "DROP TABLE ",
            "RENAME TABLE ",
            "CREATE INDEX ",
            "CREATE UNIQUE INDEX ",
            "DROP INDEX ",
            "COMMENT ON ",
        ]
        return keywords.contains { normalized.contains($0) }
    }

    public static func containsTableCatalogMutation(_ sql: String) -> Bool {
        let normalized = sql
            .replacingOccurrences(of: "\n", with: " ")
            .replacingOccurrences(of: "\t", with: " ")
            .uppercased()
            .split(whereSeparator: \.isWhitespace)
            .joined(separator: " ")
        let keywords = ["CREATE TABLE ", "DROP TABLE ", "RENAME TABLE ", " RENAME TO "]
        return keywords.contains { normalized.contains($0) }
    }
}
