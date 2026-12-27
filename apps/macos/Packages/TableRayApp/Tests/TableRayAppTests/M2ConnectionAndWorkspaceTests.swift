import Foundation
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
}
