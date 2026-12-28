import Foundation
import Testing
@testable import TableRayApp

@Suite("Inline Insert Row, Required Validation, Duplicate Row & Inline Editing")
struct InlineInsertRowTests {
    private func sampleTarget() -> AppObjectIdentity {
        AppObjectIdentity(
            connectionId: "conn_inline_test",
            configRevision: 1,
            accountContext: "tableray_rw@127.0.0.1",
            database: "sales_dev",
            schema: nil,
            objectType: .table,
            objectName: "orders"
        )
    }

    private func makeCol(
        _ ordinal: UInt32,
        _ name: String,
        _ type: String,
        nullable: Bool = false,
        isPrimaryKey: Bool = false,
        generated: Bool = false,
        autoInc: Bool = false,
        hasDefault: Bool = false,
        mode: AppColumnEditMode = .editable
    ) -> AppColumnEditInfo {
        AppColumnEditInfo(
            meta: AppColumnMeta(ordinal: ordinal, name: name, dialectType: type, nullable: nullable),
            isPrimaryKey: isPrimaryKey,
            isGenerated: generated,
            isAutoIncrementOrIdentity: autoInc,
            hasDefault: hasDefault,
            editMode: mode
        )
    }

    private func sampleCapability() -> AppTableEditCapability {
        AppTableEditCapability(
            target: sampleTarget(),
            schemaDigest: "digest_inline_v1",
            editable: true,
            readOnlyReason: nil,
            primaryKeyColumns: ["id"],
            columns: [
                makeCol(
                    0,
                    "id",
                    "bigint unsigned",
                    isPrimaryKey: true,
                    autoInc: true,
                    mode: .readOnly(reason: "PK")
                ),
                makeCol(1, "order_no", "varchar(64)"),
                makeCol(2, "amount", "decimal(18,6)"),
                makeCol(3, "status", "varchar(32)", hasDefault: true),
                makeCol(4, "customer_note", "text", nullable: true),
                makeCol(
                    5,
                    "computed_tag",
                    "varchar(32)",
                    nullable: true,
                    generated: true,
                    mode: .readOnly(reason: "Gen")
                ),
            ]
        )
    }

    @Test("appendInsertedRow uses DbDefault/Null/nil instead of illegal emptyString on required numeric columns")
    func insertInitialValuesAndRequiredValidation() {
        let cap = sampleCapability()
        var draft = TableEditDraft()
        let key = draft.appendInsertedRow(columns: cap.columns)

        #expect(draft.insertedRows.count == 1)
        let row = draft.insertedRows[0]
        #expect(row.cells[0] == .dbDefault) // auto-increment PK
        #expect(row.cells[1] == nil) // NOT NULL varchar without default -> required
        #expect(row.cells[2] == nil) // NOT NULL decimal without default -> required
        #expect(row.cells[3] == .dbDefault) // hasDefault
        #expect(row.cells[4] == .null) // nullable without default
        #expect(row.cells[5] == .dbDefault) // generated
        #expect(draft.changedCellCount == 0)
        #expect(draft.summaryText.contains("新增 1 行"))

        let missing = draft.missingRequiredCells(capability: cap)
        #expect(missing.map(\.column.meta.name) == ["order_no", "amount"])

        draft.updateInsertedCell(clientRowKey: key, columnOrdinal: 1, value: .text("DEV-2026-0099"))
        draft.updateInsertedCell(clientRowKey: key, columnOrdinal: 2, value: .decimal(raw: "12.500000", scale: 6))
        #expect(draft.missingRequiredCells(capability: cap).isEmpty)
        #expect(draft.changedCellCount == 2)

        // Reverting a required column restores nil (unset required).
        draft.revertInsertedCell(clientRowKey: key, columnInfo: cap.columns[2])
        #expect(draft.insertedRows[0].cells[2] == nil)
        #expect(draft.missingRequiredCells(capability: cap).map(\.column.meta.name) == ["amount"])
    }

    @Test("GridRowKind maps existing rows and staged insert rows continuously and picks smart initial focus column")
    func gridRowKindAndPreferredFocusColumn() {
        let cap = sampleCapability()
        var draft = TableEditDraft()
        _ = draft.appendInsertedRow(columns: cap.columns)
        _ = draft.appendInsertedRow(columns: cap.columns)

        #expect(draft.rowKind(forGridRow: 0, existingRowCount: 3) == .existing(0))
        #expect(draft.rowKind(forGridRow: 2, existingRowCount: 3) == .existing(2))
        #expect(draft.rowKind(forGridRow: 3, existingRowCount: 3) == .inserted(0))
        #expect(draft.rowKind(forGridRow: 4, existingRowCount: 3) == .inserted(1))
        #expect(draft.rowKind(forGridRow: 5, existingRowCount: 3) == nil)
        // Empty table (0 existing rows) maps row 0 directly to first inserted row.
        #expect(draft.rowKind(forGridRow: 0, existingRowCount: 0) == .inserted(0))

        let visibleCols = cap.columns.map(\.meta)
        let preferred = TableEditDraft.preferredInsertFocusColumnOrdinal(
            visibleColumns: visibleCols,
            capability: cap
        )
        #expect(preferred == 1) // skips auto-increment `id` (0) and lands on `order_no` (1)
    }

    @Test("duplicateExistingRow resets auto-increment and generated columns and skips Unloaded payloads safely")
    func duplicateRowSafety() {
        let cap = sampleCapability()
        let cols = cap.columns.map(\.meta)
        let sourceRow = AppTypedRow(values: [
            .uint64(1003),
            .text("DEV-2026-0003"),
            .decimal(raw: "99.500000", scale: 6),
            .text("paid"),
            .unloaded(byteLen: 12000, preview: "huge note..."),
            .text("AUTO_TAG"),
        ])

        var draft = TableEditDraft()
        let result = draft.duplicateExistingRow(sourceRow, columns: cols, capability: cap)
        #expect(result.skippedUnloadedColumns == ["customer_note"])
        #expect(draft.insertedRows.count == 1)
        let dup = draft.insertedRows[0]
        #expect(dup.cells[0] == .dbDefault) // auto-increment reset
        #expect(dup.cells[1] == .text("DEV-2026-0003"))
        #expect(dup.cells[2] == .decimal(raw: "99.500000", scale: 6))
        #expect(dup.cells[3] == .text("paid"))
        #expect(dup.cells[4] == .null) // unloaded nullable safely reset to NULL
        #expect(dup.cells[5] == .dbDefault) // generated reset
    }

    @Test("GridInlineEditHelper preserves sentinels on untouched Tab and blocks invalid emptyString on decimals")
    func inlineEditSentinelPreservation() {
        let cap = sampleCapability()
        let pkCol = cap.columns[0]
        let orderNoCol = cap.columns[1]
        let amountCol = cap.columns[2]
        let genCol = cap.columns[5]

        // PK editable on insert row, read-only on existing row; generated never inline editable.
        #expect(GridInlineEditHelper.canInlineEdit(columnInfo: pkCol, isInsertRow: true, currentValue: .dbDefault))
        #expect(!GridInlineEditHelper.canInlineEdit(columnInfo: pkCol, isInsertRow: false, currentValue: .uint64(1)))
        #expect(!GridInlineEditHelper.canInlineEdit(columnInfo: genCol, isInsertRow: true, currentValue: .dbDefault))
        #expect(
            !GridInlineEditHelper.canInlineEdit(
                columnInfo: orderNoCol,
                isInsertRow: false,
                currentValue: .text("line1\nline2")
            )
        )

        // Pressing Tab without modifying text preserves DbDefault / Null / nil untouched.
        let untouched = GridInlineEditHelper.resolveCommittedValue(
            text: "",
            didModify: false,
            isInsertRow: true,
            columnInfo: orderNoCol,
            originalValue: .dbDefault
        )
        #expect(!untouched.changed)
        #expect(untouched.value == .dbDefault)

        // Clearing a textual column produces .emptyString; clearing a required DECIMAL resets to nil.
        let clearedText = GridInlineEditHelper.resolveCommittedValue(
            text: "",
            didModify: true,
            isInsertRow: true,
            columnInfo: orderNoCol,
            originalValue: .text("abc")
        )
        #expect(clearedText.changed)
        #expect(clearedText.value == .emptyString)

        let clearedDecimal = GridInlineEditHelper.resolveCommittedValue(
            text: "",
            didModify: true,
            isInsertRow: true,
            columnInfo: amountCol,
            originalValue: .decimal(raw: "10.00", scale: 2)
        )
        #expect(clearedDecimal.changed)
        #expect(clearedDecimal.value == nil)
    }

    @Test("TablePasteAnalyzer supports pasting into staged insert rows including PK while skipping generated columns")
    func pasteIntoInsertedRow() {
        let cap = sampleCapability()
        let visibleCols = cap.columns.map(\.meta)
        let tsv = "2001\tDEV-2026-2001\t42.00\tpaid\tnote\tgen_ignored"
        let analysis = TablePasteAnalyzer.analyze(
            tsvText: tsv,
            context: PasteGridContext(
                anchorRow: 3, // first inserted row when existingRowCount == 3
                anchorVisibleCol: 0,
                visibleColumns: visibleCols,
                rowCount: 4,
                existingRowCount: 3,
                editCapability: cap
            )
        )
        #expect(analysis.plannedCells.count == 5) // id, order_no, amount, status, customer_note
        #expect(analysis.skippedReadOnlyCount == 1) // computed_tag (generated)
        #expect(analysis.skippedReadOnlyColumns == ["computed_tag"])
    }
}
