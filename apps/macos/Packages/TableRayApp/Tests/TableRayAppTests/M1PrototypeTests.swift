import Foundation
import Testing
@testable import TableRayApp

@Suite("M1 D01/D03 Prototype Behavior, CommandRegistry, QuickOpen & MenuBar Tests")
struct M1PrototypeTests {
    @Test("CommandRegistry enforces Space editing guard and Cmd+S local-only contract")
    func commandRegistryGuardrails() {
        let gridContext = CommandFocusContext(
            isEditingText: false,
            hasActiveObject: true,
            hasSelectedCell: true,
            isRunInFlight: false,
            isQuickOpenPresented: false,
            isInspectorOpen: false,
            hasSavableLocalFile: false
        )
        let spaceOnGrid = CommandRegistry.resolve(.toggleRowInspector, context: gridContext)
        #expect(spaceOnGrid.isEnabled)

        let editingContext = CommandFocusContext(
            isEditingText: true,
            hasActiveObject: true,
            hasSelectedCell: true
        )
        let spaceWhileEditing = CommandRegistry.resolve(.toggleRowInspector, context: editingContext)
        #expect(!spaceWhileEditing.isEnabled)
        #expect(spaceWhileEditing.disabledReason?.contains("空格") == true)

        let saveCmd = CommandRegistry.resolve(.saveLocalOnly, context: gridContext)
        #expect(!saveCmd.mutatesDatabase)
        #expect(!saveCmd.isEnabled)
        #expect(saveCmd.disabledReason?.contains("绝不向数据库提交") == true)
    }

    @Test("QuickOpenRanker prioritizes current connection, disambiguates PG schemas, and preserves selection")
    func quickOpenRankingAndSelectionStability() {
        let catalog = SyntheticDemoSource.defaultCatalogEntries()
        let ranked = QuickOpenRanker.rank(
            entries: catalog,
            currentConnectionId: "conn_demo_dev",
            query: "orders"
        )
        #expect(ranked.count == 4)
        #expect(ranked.first?.identity.connectionId == "conn_demo_dev")

        let pgSchemas = ranked.compactMap(\.identity.schema)
        #expect(Set(pgSchemas) == Set(["public", "audit"]))

        // Background refresh reordering must preserve user's selected test orders entry.
        let selectedTest = ranked.first { $0.identity.connectionId == "conn_demo_test" }
        #expect(selectedTest != nil)
        let preserved = QuickOpenRanker.preservedSelectionId(
            previousSelectedId: selectedTest?.id,
            updatedRankedEntries: ranked.reversed()
        )
        #expect(preserved == selectedTest?.id)
    }

    @MainActor
    @Test("D01 Keyboard path: Cmd+K -> select Test orders -> Space inspector -> 8 MiB full JSON -> Esc restores focus")
    func fullKeyboardLookupAndFocusRestoration() async {
        let source = SyntheticDemoSource()
        let store = WorkspaceStore(source: source)
        await store.loadCatalog(selectFirstIfEmpty: true)

        // Start in Dev window; press Cmd+K and pick Test sales.orders
        #expect(store.activeEntry?.environmentTag.tone == .dev)
        store.presentQuickOpen()
        store.quickOpenQuery = "orders"
        let testOrders = store.rankedQuickOpenEntries.first {
            $0.environmentTag.tone == .test && $0.identity.schema == nil
        }
        #expect(testOrders != nil)

        if let target = testOrders {
            await store.openObject(target)
        }
        #expect(store.activeEntry?.environmentTag.tone == .test)
        #expect(store.selectedRowIndex == 0)
        #expect(!store.isInspectorOpen)

        // Press Space on grid (non-editing) -> opens Row Inspector
        #expect(store.toggleRowInspector())
        #expect(store.isInspectorOpen)

        // Load 8 MiB Unloaded JSON field on demand
        let jsonCol = store.columns.first { $0.name == "payload_json" }
        #expect(jsonCol != nil)
        if let jsonCol {
            let loaded = await store.loadFullValueIfNeeded(rowIndex: 0, column: jsonCol)
            if case let .text(fullJson) = loaded {
                #expect(fullJson.utf8.count >= 8 * 1024 * 1024)
                #expect(fullJson.contains("测试环境超长中文JSON样本"))
            } else {
                Issue.record("Expected full 8 MiB text payload from on-demand reload")
            }
        }

        // Layered Esc: clears inspector search first, then closes inspector and increments focus restore token
        store.inspectorSearchText = "payload"
        #expect(store.dismissTopLayer())
        #expect(store.isInspectorOpen)
        #expect(store.inspectorSearchText.isEmpty)

        let tokenBefore = store.gridFocusRestoreToken
        #expect(store.dismissTopLayer())
        #expect(!store.isInspectorOpen)
        #expect(store.gridFocusRestoreToken == tokenBefore &+ 1)
        #expect(store.selectedRowIndex == 0)
    }

    @Test("MenuBar model enforces single icon for 2 minimized windows, priority Attention>Busy>Idle, and zero leakage")
    func menuBarVisibilityPriorityAndZeroLeakage() {
        var model = MenuBarVisibilityModel(preference: .whenMinimized)
        #expect(!model.shouldShowStatusItem)

        // Non-workspace window (e.g. Settings/About) must be ignored.
        model.registerWorkspaceWindowMinimized("about_win", isWorkspaceWindow: false)
        #expect(!model.shouldShowStatusItem)

        // Minimize 2 workspace windows -> single status item shown; restoring 1 keeps it; restoring last hides it.
        model.registerWorkspaceWindowMinimized("win_1", isWorkspaceWindow: true)
        model.registerWorkspaceWindowMinimized("win_2", isWorkspaceWindow: true)
        #expect(model.shouldShowStatusItem)
        #expect(model.minimizedWorkspaceWindowIDs.count == 2)

        model.registerWorkspaceWindowRestoredOrClosed("win_1")
        #expect(model.shouldShowStatusItem)

        model.registerWorkspaceWindowRestoredOrClosed("win_2")
        #expect(!model.shouldShowStatusItem)

        // Priority: Attention > Busy > Idle
        #expect(model.effectiveStatusState == .idle)
        model.hasRunningWork = true
        #expect(model.effectiveStatusState == .busy)
        model.hasPendingVerification = true
        #expect(model.effectiveStatusState == .attention)

        // Zero sensitive information in menu items
        let titles = model.menuItemTitles(workspaceWindowCount: 2).joined(separator: " | ").lowercased()
        let forbiddenTokens = ["localhost", "127.0.0.1", "sales", "orders", "select", "password", "mysql", "postgres"]
        for token in forbiddenTokens {
            #expect(!titles.contains(token))
        }
    }

    @Test("TypedValueFormatter distinguishes NULL, EmptyString, Unloaded, DbDefault, UInt64, and Decimal precision")
    func typedValueFormatterSentinels() {
        let nullDisp = TypedValueFormatter.gridDisplay(for: .null)
        let emptyDisp = TypedValueFormatter.gridDisplay(for: .emptyString)
        let defaultDisp = TypedValueFormatter.gridDisplay(for: .dbDefault)
        let unloadedDisp = TypedValueFormatter.gridDisplay(
            for: .unloaded(byteLen: 8 * 1024 * 1024, preview: "{}")
        )
        let decDisp = TypedValueFormatter.gridDisplay(
            for: .decimal(raw: "12345678901234567890.000100", scale: 6)
        )
        let maxU64 = TypedValueFormatter.exactRawString(for: .uint64(UInt64.max))

        #expect(nullDisp.text == "NULL" && nullDisp.isSentinel)
        #expect(emptyDisp.text == "空字符串" && emptyDisp.isSentinel)
        #expect(defaultDisp.text == "DEFAULT" && defaultDisp.isSentinel)
        #expect(unloadedDisp.text.contains("8.0 MiB") && unloadedDisp.isSentinel)
        #expect(decDisp.text == "12345678901234567890.000100" && decDisp.isNumeric)
        #expect(maxU64 == "18446744073709551615")
    }

    @MainActor
    @Test("D03 End-to-End Live Dual-DB Read through WorkspaceStore (when Docker fixtures are active)")
    func liveDualDatabaseEndToEndRead() async throws {
        let caURL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
            .appendingPathComponent("../../../fixtures/.generated/certs/ca.crt")
            .standardizedFileURL
        guard let caPem = try? String(contentsOf: caURL, encoding: .utf8) else {
            return
        }

        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-d03-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let liveSource = LiveEngineGridSource(engine: client, customCaPem: caPem)
        let store = WorkspaceStore(source: liveSource)
        await store.loadCatalog(selectFirstIfEmpty: false)

        // Verify MySQL 8.4 test orders, PG 17 test orders, and MySQL permission error through the exact same UI store.
        let targets = store.catalog
        let mysqlOrders = targets.first { $0.dialect == .mysql84 && $0.identity.database == "sales_test" }
        let pgOrders = targets.first { $0.dialect == .postgres17 && $0.identity.schema == "sales_test" }
        let restricted = targets.first { $0.identity.objectName == "restricted_secrets" }

        if let mysqlOrders {
            await store.openObject(mysqlOrders)
            #expect(store.rows.count == 3)
            #expect(store.firstBatchLatencyMs <= 150.0)
            print(String(
                format: "[D03-Swift/MySQL] orders loaded: rows=%d firstBatch=%.2fms",
                store.rows.count,
                store.firstBatchLatencyMs
            ))
        }
        if let pgOrders {
            await store.openObject(pgOrders)
            #expect(store.rows.count == 3)
            #expect(store.firstBatchLatencyMs <= 150.0)
            print(String(
                format: "[D03-Swift/PG] orders loaded: rows=%d firstBatch=%.2fms",
                store.rows.count,
                store.firstBatchLatencyMs
            ))
        }
        if let restricted {
            await store.openObject(restricted)
            if case .permissionDenied = store.displayState {
                // Expected honest permission error
            } else {
                Issue.record("Expected permissionDenied for restricted_secrets, got \(store.displayState)")
            }
        }
        await liveSource.closeAllSessions()
    }
}
