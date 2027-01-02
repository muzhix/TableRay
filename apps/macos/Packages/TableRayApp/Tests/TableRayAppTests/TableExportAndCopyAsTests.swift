import Foundation
import Testing
@testable import TableRayApp

@Suite("Table Export Benchmark & Copy As (ADR-0013)")
struct TableExportAndCopyAsTests {
    private func sampleColumns() -> [AppColumnMeta] {
        [
            AppColumnMeta(ordinal: 0, name: "id", dialectType: "bigint unsigned", nullable: false),
            AppColumnMeta(ordinal: 1, name: "note", dialectType: "text", nullable: true),
            AppColumnMeta(ordinal: 2, name: "amount", dialectType: "decimal(18,2)", nullable: false),
            AppColumnMeta(ordinal: 3, name: "payload", dialectType: "blob", nullable: true),
        ]
    }

    private func sampleRows() -> [AppTypedRow] {
        [
            AppTypedRow(values: [
                .uint64(UInt64.max),
                .text("a|b\nline2"),
                .decimal(raw: "-42.50", scale: 2),
                .blob(bytes: Data([0xDE, 0xAD]), totalLen: 2),
            ]),
            AppTypedRow(values: [
                .int64(2),
                .null,
                .decimal(raw: "100.00", scale: 2),
                .emptyString,
            ]),
        ]
    }

    private func sampleMysqlTarget() -> AppObjectIdentity {
        AppObjectIdentity(
            connectionId: "conn_my",
            configRevision: 1,
            accountContext: "root@localhost",
            database: "sales",
            schema: nil,
            objectType: .table,
            objectName: "orders"
        )
    }

    @Test("CommandRegistry resolves exportData (⌘⇧E) and openTaskCenter (⌘⇧J)")
    func commandRegistryIncludesExportAndTaskCenter() {
        let idle = CommandFocusContext(hasActiveObject: false)
        let exportDisabled = CommandRegistry.resolve(.exportData, context: idle)
        #expect(!exportDisabled.isEnabled)
        #expect(exportDisabled.shortcutDisplay == "⌘⇧E")
        #expect(exportDisabled.disabledReason != nil)

        let active = CommandFocusContext(hasActiveObject: true)
        let exportEnabled = CommandRegistry.resolve(.exportData, context: active)
        #expect(exportEnabled.isEnabled)
        #expect(!exportEnabled.mutatesDatabase)

        let taskCenter = CommandRegistry.resolve(.openTaskCenter, context: idle)
        #expect(taskCenter.isEnabled)
        #expect(taskCenter.shortcutDisplay == "⌘⇧J")

        let dbExportDisabled = CommandRegistry.resolve(.exportDatabaseSql, context: idle)
        #expect(!dbExportDisabled.isEnabled)
        #expect(dbExportDisabled.disabledReason != nil)
        #expect(!dbExportDisabled.mutatesDatabase)

        let dbExportEnabled = CommandRegistry.resolve(
            .exportDatabaseSql,
            context: CommandFocusContext(hasActiveDatabase: true)
        )
        #expect(dbExportEnabled.isEnabled)
        #expect(dbExportEnabled.disabledReason == nil)
    }

    @Test("CSV UTF-8 BOM, custom delimiter, Base64 binary, and column projection")
    func enhancedCsvExportOptions() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-export-csv-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let tsvUrl = tempDir.appendingPathComponent("projected.tsv")
        let tsvSpec = AppExportSpec(
            scope: .loadedBuffer(
                columns: sampleColumns(),
                rows: sampleRows(),
                isTruncated: false,
                selectedColumns: ["id", "payload"]
            ),
            format: .csv(
                mode: .rfc4180Lossless,
                nullSentinel: .emptyUnquoted,
                includeHeader: true,
                delimiter: UInt8(ascii: "\t"),
                lineEnding: .unixLf,
                encoding: .utf8Bom,
                binaryEncoding: .base64
            ),
            targetLabel: "sales.orders"
        )
        let tsvOut = try await client.startExport(spec: tsvSpec, targetPath: tsvUrl.path, password: nil)
        #expect(!tsvOut.cancelled)
        #expect(tsvOut.rowsWritten == 2)
        let rawBytes = try Data(contentsOf: tsvUrl)
        #expect(rawBytes.starts(with: [0xEF, 0xBB, 0xBF]))
        let tsvText = try #require(String(bytes: rawBytes.dropFirst(3), encoding: .utf8))
        #expect(tsvText.contains("id\tpayload\n"))
        #expect(tsvText.contains("18446744073709551615\t3q0=\n"))
    }

    @Test("PostgreSQL SQL script export emits exact literals and records outputPath in TaskProgress")
    func postgresSqlScriptExportAndTaskOutputPath() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-export-sql-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let sqlUrl = tempDir.appendingPathComponent("pg_rows.sql")
        let pgTarget = AppObjectIdentity(
            connectionId: "conn_pg",
            configRevision: 1,
            accountContext: "postgres@localhost",
            database: "sales",
            schema: "public",
            objectType: .table,
            objectName: "orders"
        )
        let sqlSpec = AppExportSpec(
            scope: .loadedBuffer(
                sourceIdentity: pgTarget,
                columns: sampleColumns(),
                rows: sampleRows(),
                isTruncated: false
            ),
            format: .sqlScript(options: AppSqlExportOptions(
                engineKind: .postgres,
                content: .dataOnly,
                insertStyle: .insertIgnore(maxRowsPerStmt: 50, maxBytesPerStmt: 65536)
            )),
            targetLabel: "sales.public.orders"
        )
        let sqlOut = try await client.startExport(spec: sqlSpec, targetPath: sqlUrl.path, password: nil)
        #expect(sqlOut.rowsWritten == 2)
        let sqlText = try String(contentsOf: sqlUrl, encoding: .utf8)
        #expect(sqlText.contains("SET standard_conforming_strings = on;"))
        #expect(sqlText.contains("INSERT INTO \"public\".\"orders\""))
        #expect(sqlText.contains("'\\xdead'::bytea"))
        #expect(sqlText.contains("ON CONFLICT DO NOTHING;"))

        let jobs = try client.listTaskJobs(limit: 10)
        let sqlJob = try #require(jobs.first { $0.taskId == sqlOut.taskId })
        #expect(sqlJob.progress.outputPath == sqlUrl.path)
    }

    @Test("formatRowsCopyAs supports SQL INSERT/UPDATE, TSV, and Markdown")
    func copyAsFormattingOutputs() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-copyas-fmt-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let target = sampleMysqlTarget()

        let insertSql = try client.formatRowsCopyAs(request: AppCopyAsRequest(
            engineKind: .mysql,
            target: target,
            columns: sampleColumns(),
            rows: sampleRows(),
            primaryKeyColumns: ["id"],
            format: .sqlInsert(includeColumnNames: true, extended: true)
        ))
        #expect(insertSql.contains("INSERT INTO `orders` (`id`, `note`, `amount`, `payload`) VALUES "))
        #expect(insertSql.contains("X'DEAD'"))

        let updateSql = try client.formatRowsCopyAs(request: AppCopyAsRequest(
            engineKind: .mysql,
            target: target,
            columns: sampleColumns(),
            rows: [sampleRows()[0]],
            primaryKeyColumns: ["id"],
            format: .sqlUpdate
        ))
        #expect(updateSql.contains("UPDATE `orders` SET "))
        #expect(updateSql.contains("WHERE `id` = 18446744073709551615;"))

        let markdown = try client.formatRowsCopyAs(request: AppCopyAsRequest(
            engineKind: .mysql,
            target: target,
            columns: sampleColumns(),
            rows: sampleRows(),
            primaryKeyColumns: ["id"],
            format: .markdownTable
        ))
        #expect(markdown.contains("a\\|b<br>line2"))
        #expect(markdown.contains("*NULL*"))

        let tsvHeaderOnly = try client.formatRowsCopyAs(request: AppCopyAsRequest(
            engineKind: .mysql,
            target: target,
            columns: sampleColumns(),
            rows: sampleRows(),
            primaryKeyColumns: ["id"],
            format: .tsv(includeHeader: true, headerOnly: true)
        ))
        #expect(tsvHeaderOnly == "id\tnote\tamount\tpayload")
    }

    @Test("formatRowsCopyAs rejects missing PK for SQL UPDATE and rejects Unloaded cells")
    func copyAsSafetyGuards() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-copyas-guard-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let target = sampleMysqlTarget()

        #expect(throws: Error.self) {
            _ = try client.formatRowsCopyAs(request: AppCopyAsRequest(
                engineKind: .mysql,
                target: target,
                columns: sampleColumns(),
                rows: sampleRows(),
                primaryKeyColumns: [],
                format: .sqlUpdate
            ))
        }

        let unloadedRow = AppTypedRow(values: [
            .int64(1),
            .unloaded(byteLen: 9999, preview: "trunc..."),
            .decimal(raw: "1.00", scale: 2),
            .null,
        ])
        #expect(throws: Error.self) {
            _ = try client.formatRowsCopyAs(request: AppCopyAsRequest(
                engineKind: .mysql,
                target: target,
                columns: sampleColumns(),
                rows: [unloadedRow],
                primaryKeyColumns: ["id"],
                format: .tsv(includeHeader: false, headerOnly: false)
            ))
        }
    }
}
