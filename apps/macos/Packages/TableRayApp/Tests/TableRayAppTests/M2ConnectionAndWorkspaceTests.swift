import Foundation
import Security
import Testing
@testable import TableRayApp

@Suite("M2-03/M2-05: Keychain Isolation, Profile Revisions, Unique Tabs & Close Protection")
struct M2ConnectionAndWorkspaceTests {
    @Test("InMemoryKeychainStore isolates credentials per channel service")
    func keychainStoreRoundtripAndDelete() throws {
        let store = InMemoryKeychainStore(serviceName: "app.tableray.TableRay.debug.credentials")
        try store.saveSecret("secret-pass-1", forAccount: "cred_dev_1")
        #expect(try store.loadSecret(forAccount: "cred_dev_1") == "secret-pass-1")
        try store.saveSecret("secret-pass-2", forAccount: "cred_dev_1")
        #expect(try store.loadSecret(forAccount: "cred_dev_1") == "secret-pass-2")
        try store.deleteSecret(forAccount: "cred_dev_1")
        #expect(try store.loadSecret(forAccount: "cred_dev_1") == nil)
    }

    @Test("EngineClient persists profiles, enforces config_revision, and strips credentials on sanitized export")
    func engineClientProfileGovernanceAndSanitizedExport() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-m2-prof-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let created = try client.saveProfile(
            AppProfileDraft(
                name: "Test PG",
                groupName: "QA",
                environmentTag: .test,
                safetyProfile: .protected,
                dialect: .postgres17,
                host: "127.0.0.1",
                port: 15432,
                username: "tableray_ro",
                defaultDatabase: "tableray_m0",
                tlsPolicy: .verifyFull(customCaPem: nil),
                credentialRef: "cred_secret_ref_must_never_export"
            )
        )
        #expect(created.profile.configRevision == 1)
        #expect(created.revisionIncremented)

        // Display-only rename keeps config_revision = 1
        let renamed = try client.saveProfile(
            AppProfileDraft(
                connectionId: created.profile.connectionId,
                name: "Test PG Renamed",
                groupName: "QA-2",
                environmentTag: .staging,
                safetyProfile: .protected,
                dialect: .postgres17,
                host: "127.0.0.1",
                port: 15432,
                username: "tableray_ro",
                defaultDatabase: "tableray_m0",
                tlsPolicy: .verifyFull(customCaPem: nil),
                credentialRef: "cred_secret_ref_must_never_export"
            )
        )
        #expect(renamed.profile.configRevision == 1)
        #expect(!renamed.revisionIncremented)

        // Sanitized export must contain zero credential references
        let json = try client.exportProfilesSanitized(selectedIds: [created.profile.connectionId])
        #expect(!json.contains("cred_secret_ref_must_never_export"))
        #expect(!json.contains("credential_ref"))

        let tempDir2 = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-m2-imp-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir2) }
        let client2 = try EngineClient(dataDir: tempDir2)
        let imported = try client2.importProfilesSanitized(jsonPayload: json)
        #expect(imported.count == 1)
        #expect(imported[0].credentialRef == nil)
        #expect(imported[0].name == "Test PG Renamed")
    }

    @Test("UniqueTabRegistry enforces one tab per ObjectIdentity within a single workspace window")
    func uniqueTabRegistryDeduplicatesSameTableAndDistinguishesPgSchemas() {
        var registry = UniqueTabRegistry()
        let publicOrders = AppObjectIdentity(
            connectionId: "conn_1",
            configRevision: 1,
            accountContext: "ro@localhost:15432",
            database: "tableray_m0",
            schema: "public",
            objectType: .table,
            objectName: "orders"
        )
        let auditOrders = AppObjectIdentity(
            connectionId: "conn_1",
            configRevision: 1,
            accountContext: "ro@localhost:15432",
            database: "tableray_m0",
            schema: "audit",
            objectType: .table,
            objectName: "orders"
        )

        let first = registry.openOrFocusTable(publicOrders)
        #expect(!first.wasAlreadyOpen)
        let second = registry.openOrFocusTable(auditOrders)
        #expect(!second.wasAlreadyOpen)
        #expect(registry.tabs.count == 2)

        // Re-opening public.orders must focus existing tab without opening a duplicate
        let reopen = registry.openOrFocusTable(publicOrders)
        #expect(reopen.wasAlreadyOpen)
        #expect(reopen.tabId == first.tabId)
        #expect(registry.tabs.count == 2)
        #expect(registry.activeTabId == first.tabId)
    }

    @Test("CloseProtectionGuard blocks active or PG-aborted transactions and dirty SQL tabs")
    func closeProtectionGuardEnforcesTransactionAndDirtyChecks() {
        #expect(
            CloseProtectionGuard.evaluateSqlTabClose(
                tabTitle: "查询 1",
                transactionState: .autoCommit,
                isDirtyLocalFile: false
            ) == .allowImmediateClose
        )
        #expect(
            CloseProtectionGuard.evaluateSqlTabClose(
                tabTitle: "查询 1",
                transactionState: .inTransactionAborted,
                isDirtyLocalFile: false
            ) == .requireTransactionRollback(tabTitle: "查询 1", txState: .inTransactionAborted)
        )
        #expect(
            CloseProtectionGuard.evaluateSqlTabClose(
                tabTitle: "report.sql",
                transactionState: .autoCommit,
                isDirtyLocalFile: true
            ) == .requireUnsavedSqlDecision(tabTitle: "report.sql")
        )
    }

    @Test("LosslessClipboardFormatter preserves uint64, decimal trailing zeros, and multiline UTF-8 JSON")
    func losslessClipboardFormatterPreservesExactSemantics() {
        #expect(LosslessClipboardFormatter.rawCopyString(for: .uint64(18_446_744_073_709_551_615))
            == "18446744073709551615")
        #expect(LosslessClipboardFormatter.rawCopyString(for: .decimal(raw: "4520.000100", scale: 6))
            == "4520.000100")
        let json = "{\n  \"msg\": \"测试中文多行JSON\"\n}"
        #expect(LosslessClipboardFormatter.rawCopyString(for: .text(json)) == json)
        #expect(LosslessClipboardFormatter.rawCopyString(for: .emptyString).isEmpty)
        #expect(LosslessClipboardFormatter.rawCopyString(for: .null) == "NULL")
    }

    @Test("ConnectionFormHelper strips commas from ports and formats endpoints cleanly")
    func connectionFormPortSanitization() {
        let withComma = ConnectionFormHelper.sanitizePortInput("3,306")
        #expect(withComma.text == "3306")
        #expect(withComma.port == 3306)

        let pgPort = ConnectionFormHelper.sanitizePortInput("15432")
        #expect(pgPort.text == "15432")
        #expect(pgPort.port == 15432)

        #expect(ConnectionFormHelper.sanitizePortInput("0").port == nil)
        #expect(ConnectionFormHelper.sanitizePortInput("70000").port == nil)
        #expect(ConnectionFormHelper.sanitizePortInput("").port == nil)

        let endpoint = ConnectionFormHelper.formatEndpoint(dialect: .mysql84, host: "127.0.0.1", port: 3306)
        #expect(endpoint == "MySQL 8.4 · 127.0.0.1:3306")
        #expect(!endpoint.contains(","))
    }

    @Test("EnvironmentTag canonical id roundtrips cleanly across SQLite persistence")
    func environmentTagRoundtripsWithCanonicalId() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-m2-envtag-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let saved = try client.saveProfile(
            AppProfileDraft(
                name: "Staging MySQL",
                environmentTag: .staging,
                safetyProfile: .protected,
                dialect: .mysql84,
                host: "127.0.0.1",
                port: 3306,
                username: "ro",
                tlsPolicy: .disabled
            )
        )
        #expect(saved.profile.environmentTag == .staging)
        let listed = try client.listProfiles()
        #expect(listed.first?.environmentTag == .staging)
    }

    @Test("Lazy password resolution skips Keychain when typed and reports authorization denial clearly")
    func lazyPasswordResolutionAndKeychainErrorSemantics() throws {
        final class SpyKeychain: KeychainStoring, @unchecked Sendable {
            let serviceName = "app.tableray.TableRay.test.spy"
            var loadCount = 0
            var stored: [String: String] = ["cred_1": "from-keychain"]
            func saveSecret(_ secret: String, forAccount account: String) throws { stored[account] = secret }
            func loadSecret(forAccount account: String) throws -> String? {
                loadCount += 1
                return stored[account]
            }

            func deleteSecret(forAccount account: String) throws { stored.removeValue(forKey: account) }
        }

        let spy = SpyKeychain()
        // Typed replacement password must NOT touch Keychain
        let direct = try ConnectionFormHelper.resolveActionPassword(
            typedPassword: "new-typed-password",
            credentialRef: "cred_1",
            keychain: spy
        )
        #expect(direct == "new-typed-password")
        #expect(spy.loadCount == 0)

        // Empty input with credentialRef reads Keychain once on demand
        let lazy = try ConnectionFormHelper.resolveActionPassword(
            typedPassword: "",
            credentialRef: "cred_1",
            keychain: spy
        )
        #expect(lazy == "from-keychain")
        #expect(spy.loadCount == 1)

        // Authorization denial status codes produce actionable localized guidance
        let denied = KeychainStoreError.osStatus(errSecUserCanceled)
        #expect(denied.isAuthorizationDenied)
        #expect(denied.localizedDescription.contains("始终允许"))
    }
}

@Suite("Workspace UI Redesign: Grid Layout, Multi-Filter & SQL Cursor Metrics")
struct WorkspaceRedesignTests {
    @Test("GridColumnLayoutHelper cycles 3-state sort, sizes columns smartly, and formats honest pagination")
    @MainActor
    func gridLayoutAndSortingHelpers() {
        let asc = GridColumnLayoutHelper.nextSortState(clickedColumn: "id", currentSorts: [])
        #expect(asc == [AppSortSpec(columnName: "id", ascending: true)])
        let desc = GridColumnLayoutHelper.nextSortState(clickedColumn: "id", currentSorts: asc)
        #expect(desc == [AppSortSpec(columnName: "id", ascending: false)])
        let reset = GridColumnLayoutHelper.nextSortState(clickedColumn: "id", currentSorts: desc)
        #expect(reset.isEmpty)

        #expect(GridColumnLayoutHelper
            .paginationSummary(pageOffset: 0, rowCount: 26, hasNext: false) == "第 1–26 行（已达末页）")
        #expect(GridColumnLayoutHelper
            .paginationSummary(pageOffset: 100, rowCount: 100, hasNext: true) == "第 101–200 行 · 有下一页")
        #expect(GridColumnLayoutHelper.rowNumberColumnWidth(pageOffset: 0, rowCount: 26) == 40)
        #expect(GridColumnLayoutHelper.rowNumberColumnWidth(pageOffset: 100_000, rowCount: 100) >= 64)

        let shortCol = AppColumnMeta(ordinal: 0, name: "id", dialectType: "int", nullable: false)
        let longCol = AppColumnMeta(ordinal: 1, name: "object_key", dialectType: "varchar(255)", nullable: true)
        let rows = [
            AppTypedRow(values: [.int64(1), .text("resources/res_01J8A9K2M4P7Q9R1S3T5/image_preview.png")]),
        ]
        let shortWidth = GridColumnLayoutHelper.estimateInitialWidth(
            column: shortCol,
            sampleRows: rows,
            cellFont: SemanticTokens.gridCellNSFont(),
            headerFont: SemanticTokens.gridHeaderNSFont
        )
        let longWidth = GridColumnLayoutHelper.estimateInitialWidth(
            column: longCol,
            sampleRows: rows,
            cellFont: SemanticTokens.gridCellNSFont(),
            headerFont: SemanticTokens.gridHeaderNSFont
        )
        #expect(longWidth > shortWidth)
        #expect(longWidth <= 360)

        let json = GridColumnLayoutHelper.rowAsPrettyJson(columns: [shortCol, longCol], row: rows[0])
        #expect(json.contains("\"id\" : 1"))
        #expect(json.contains("object_key"))
    }

    @Test("FilterDraftRow and SqlCursorMetrics accurately model multi-filter drafts and 1-based coordinates")
    func filterDraftAndSqlCursorMetrics() {
        let intDraft = FilterDraftRow(columnName: "id", filterOp: .equal, valueText: "42")
        #expect(intDraft.toAppFilterCondition()?.value == .int64(42))

        let nullDraft = FilterDraftRow(columnName: "note", filterOp: .isNull, valueText: "ignored")
        let nullCond = nullDraft.toAppFilterCondition()
        #expect(nullCond?.filterOp == .isNull)
        #expect(nullCond?.value == nil)

        let sql = "SELECT id\nFROM orders\nWHERE status = 'PAID';"
        let posLine2 = SqlCursorMetrics.position(in: sql, selectionUTF16: NSRange(location: 15, length: 6))
        #expect(posLine2.line == 2)
        #expect(posLine2.column == 6)
        #expect(posLine2.selectionLength == 6)
        #expect(posLine2.statusSummary == "行 2, 列 6 · 已选 6 字符")

        // Leading sidebar drag grows right and clamps cleanly; trailing inspector drag grows left
        #expect(
            WorkspaceSplitLayoutHelper.clampedWidth(
                baseWidth: 232, dragDelta: 40, minWidth: 196, maxWidth: 360, isLeadingPanel: true
            ) == 272
        )
        #expect(
            WorkspaceSplitLayoutHelper.clampedWidth(
                baseWidth: 232, dragDelta: -120, minWidth: 196, maxWidth: 360, isLeadingPanel: true
            ) == 196
        )
        #expect(
            WorkspaceSplitLayoutHelper.clampedWidth(
                baseWidth: 320, dragDelta: -50, minWidth: 260, maxWidth: 460, isLeadingPanel: false
            ) == 370
        )
    }

    @MainActor
    @Test("ConnectedWorkspaceController opens local .sql files cleanly, deduplicates by URL, and saves back to disk")
    func openAndSaveLocalSqlFileInWorkspace() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-local-sql-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let sqlFileURL = tempDir.appendingPathComponent("report_query.sql")
        let initialSql = "SELECT id, total_cents FROM orders WHERE status = 'PAID';\n"
        try initialSql.write(to: sqlFileURL, atomically: true, encoding: .utf8)

        let engine = try EngineClient(dataDir: tempDir)
        let saved = try engine.saveProfile(
            AppProfileDraft(
                name: "Local Test DB",
                groupName: "默认分组",
                environmentTag: .dev,
                safetyProfile: .standard,
                dialect: .mysql84,
                host: "127.0.0.1",
                port: 1,
                username: "root",
                defaultDatabase: "sales",
                tlsPolicy: .disabled
            )
        )
        let controller = ConnectedWorkspaceController(
            profile: saved.profile,
            password: "",
            engine: engine
        )

        let tabId = await controller.openSqlTabFromLocalFile(url: sqlFileURL)
        #expect(tabId != nil)
        #expect(controller.sqlTabs.count == 1)
        #expect(controller.sqlTabs.first?.title == "report_query.sql")
        #expect(controller.sqlTabs.first?.sqlText == initialSql)
        #expect(controller.sqlTabs.first?.fileURL == sqlFileURL)
        #expect(controller.sqlTabs.first?.isDirty == false)

        // Re-opening the exact same local file focuses the existing tab instead of duplicating it.
        let reopenedId = await controller.openSqlTabFromLocalFile(url: sqlFileURL)
        #expect(reopenedId == tabId)
        #expect(controller.sqlTabs.count == 1)

        // Editing marks dirty; saveSqlTabToLocalFile writes back to the bound fileURL without prompting.
        if let tabId {
            let updatedSql = initialSql + "LIMIT 50;\n"
            controller.tabRegistry.updateSqlTab(id: tabId) { $0.sqlText = updatedSql }
            #expect(controller.sqlTabs.first?.isDirty == true)

            controller.saveSqlTabToLocalFile(tabId: tabId)
            #expect(controller.sqlTabs.first?.isDirty == false)
            #expect(try String(contentsOf: sqlFileURL, encoding: .utf8) == updatedSql)
        }
    }
}
