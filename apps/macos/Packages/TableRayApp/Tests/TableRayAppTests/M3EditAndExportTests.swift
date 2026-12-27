import Foundation
import Testing
@testable import TableRayApp

@Suite("M3 Controlled Row Editing, Paste Bounds, Close Protection & Export/Task Center")
struct M3EditAndExportTests {
    private func sampleTarget() -> AppObjectIdentity {
        AppObjectIdentity(
            connectionId: "conn_m3_test",
            configRevision: 1,
            accountContext: "tableray_rw@127.0.0.1",
            database: "tableray_m3",
            schema: nil,
            objectType: .table,
            objectName: "orders_m3"
        )
    }

    private func sampleCapability() -> AppTableEditCapability {
        AppTableEditCapability(
            target: sampleTarget(),
            schemaDigest: "digest_v1",
            editable: true,
            readOnlyReason: nil,
            primaryKeyColumns: ["id"],
            columns: [
                AppColumnEditInfo(
                    meta: AppColumnMeta(ordinal: 0, name: "id", dialectType: "bigint unsigned", nullable: false),
                    isPrimaryKey: true,
                    isGenerated: false,
                    isAutoIncrementOrIdentity: true,
                    hasDefault: true,
                    editMode: .readOnly(reason: "PK")
                ),
                AppColumnEditInfo(
                    meta: AppColumnMeta(ordinal: 1, name: "status", dialectType: "varchar(32)", nullable: false),
                    isPrimaryKey: false,
                    isGenerated: false,
                    isAutoIncrementOrIdentity: false,
                    hasDefault: false,
                    editMode: .editable
                ),
                AppColumnEditInfo(
                    meta: AppColumnMeta(ordinal: 2, name: "remark", dialectType: "varchar(255)", nullable: true),
                    isPrimaryKey: false,
                    isGenerated: false,
                    isAutoIncrementOrIdentity: false,
                    hasDefault: false,
                    editMode: .editable
                ),
                AppColumnEditInfo(
                    meta: AppColumnMeta(ordinal: 3, name: "raw_bin", dialectType: "varbinary(64)", nullable: true),
                    isPrimaryKey: false,
                    isGenerated: false,
                    isAutoIncrementOrIdentity: false,
                    hasDefault: false,
                    editMode: .nullOnlyWhenNullable(reason: "binary")
                ),
            ]
        )
    }

    @Test("TableEditDraft stages updates/deletes/inserts, supports Cmd+Z undo, and captures ADR-0001 baselines")
    func editDraftUndoAndSubmissionBaselines() {
        let cap = sampleCapability()
        let cols = cap.columns.map(\.meta)
        let rows = [
            AppTypedRow(values: [
                .uint64(1001),
                .text("pending"),
                .text("init-1"),
                .blob(bytes: Data([0xDE, 0xAD]), totalLen: 2),
            ]),
            AppTypedRow(values: [
                .uint64(1002),
                .text("pending"),
                .unloaded(byteLen: 9000, preview: "{\"big..."),
                .null,
            ]),
        ]

        var draft = TableEditDraft()
        draft.setCellValue(rowIndex: 0, columnOrdinal: 2, newValue: .text("edited-1"), baseline: .text("init-1"))
        draft.toggleDeleteRow(1)
        #expect(draft.affectedRowCount == 2)
        #expect(draft.badge(rowIndex: 0, columnOrdinal: 2) == .modified)
        #expect(draft.badge(rowIndex: 1, columnOrdinal: 1) == .deleted)

        let sub = draft.buildSubmission(
            target: sampleTarget(),
            capability: cap,
            columns: cols,
            rows: rows,
            loadedFullValues: [:]
        )
        #expect(sub.updates.count == 1)
        #expect(sub.updates[0].loadedOriginalCells.count == 4)
        #expect(sub.updates[0].changedCells.count == 1)
        #expect(sub.deletes.count == 1)

        draft.undoLast()
        #expect(draft.deletedRowIndices.isEmpty)
        #expect(draft.affectedRowCount == 1)

        draft.undoLast()
        #expect(!draft.hasChanges)
    }

    @Test("TablePasteAnalyzer flags out-of-bounds and read-only hits for explicit preview")
    func pasteAnalyzerRequiresPreviewOnBoundsOrReadOnly() {
        let cap = sampleCapability()
        let visibleCols = cap.columns.map(\.meta)
        // Starting at row 0, col 0 (PK) with 3 rows x 5 cols when table has 2 rows x 4 cols.
        let tsv = "999\tpaid\tnote1\tbin_text\textra\n998\tshipped\tnote2\tbin2\textra2\n997\tdone\tnote3\tbin3\textra3"
        let analysis = TablePasteAnalyzer.analyze(
            tsvText: tsv,
            context: PasteGridContext(
                anchorRow: 0,
                anchorVisibleCol: 0,
                visibleColumns: visibleCols,
                rowCount: 2,
                editCapability: cap
            )
        )
        #expect(analysis.requiresPreviewConfirmation)
        #expect(analysis.outOfBoundsRowCount == 1)
        #expect(analysis.outOfBoundsColumnCount == 2)
        #expect(analysis.skippedReadOnlyCount == 4) // 2 PK cells + 2 binary cells
        #expect(analysis.plannedCells.count == 4) // status + remark on rows 0 and 1
    }

    @Test("CloseProtectionGuard protects dirty table EditDraft and MenuBar enforces Attention > Busy > Idle")
    func closeProtectionAndMenuBarPriority() {
        var draft = TableEditDraft()
        let emptyClose = CloseProtectionGuard.evaluateTableTabClose(tabTitle: "orders", editDraft: draft)
        #expect(emptyClose == .allowImmediateClose)

        draft.setCellValue(rowIndex: 0, columnOrdinal: 1, newValue: .text("paid"), baseline: .text("pending"))
        let decision = CloseProtectionGuard.evaluateTableTabClose(tabTitle: "orders", editDraft: draft)
        #expect(decision == .requireEditDraftDecision(tabTitle: "orders", modifiedRowCount: 1))

        let attention = AppAttentionSummary(openVerificationCount: 1, failedAttentionCount: 0, runningTaskCount: 2)
        #expect(attention.menuBarState == .attention)
        let busy = AppAttentionSummary(openVerificationCount: 0, failedAttentionCount: 0, runningTaskCount: 1)
        #expect(busy.menuBarState == .busy)
        #expect(AppAttentionSummary.idle.menuBarState == .idle)
    }

    @Test("EngineClient M3 export preview and local atomic CSV/JSON export roundtrip")
    func engineClientExportPreviewAndLocalAtomicExport() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-m3-swift-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let safeCsv = AppExportFormat.csv(
            mode: .spreadsheetSafe,
            nullSentinel: .custom("\\N"),
            includeHeader: true,
            delimiter: UInt8(ascii: ",")
        )
        let preview = client.previewExportSample(format: safeCsv)
        #expect(preview.previewText.contains("\\N"))
        #expect(preview.previewText.contains("'-") == false) // -42.50 decimal remains numeric!
        #expect(preview.previewText.contains("'=SUM(A1:A2)"))

        let outURL = tempDir.appendingPathComponent("out.csv")
        let spec = AppExportSpec(
            scope: .loadedBuffer(
                columns: [
                    AppColumnMeta(ordinal: 0, name: "id", dialectType: "bigint", nullable: false),
                    AppColumnMeta(ordinal: 1, name: "note", dialectType: "text", nullable: true),
                ],
                rows: [
                    AppTypedRow(values: [.int64(1), .null]),
                    AppTypedRow(values: [.int64(2), .emptyString]),
                ],
                isTruncated: false
            ),
            format: safeCsv,
            targetLabel: "unit_test"
        )
        let outcome = try await client.startExport(spec: spec, targetPath: outURL.path, password: nil)
        #expect(!outcome.cancelled)
        #expect(outcome.rowsWritten == 2)
        let exported = try String(contentsOf: outURL, encoding: .utf8)
        #expect(exported.contains("1,\\N"))
        #expect(exported.contains("2,\"\""))

        let jobs = try client.listTaskJobs(limit: 10)
        #expect(jobs.contains { $0.taskId == outcome.taskId && $0.status == .succeeded })
    }
}
