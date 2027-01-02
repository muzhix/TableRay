import AppKit
import Foundation
import Testing
@testable import TableRayApp

@Suite("Database Multi-Table Export Entries")
struct DatabaseMultiTableExportTests {
    @MainActor
    @Test("MySQL focused active database opens multi-table export sheet with accessible tables only")
    func mysqlActiveDatabaseMultiTableSheetResolution() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-mysql-db-sheet-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let controller = try makeMySqlController(tempDir: tempDir)
        let tablesSection = try #require(controller.treeRoots.first)
        if case let .section(_, _, containerDb) = tablesSection.kind {
            #expect(containerDb == "t05_dev")
        } else {
            Issue.record("Expected focused MySQL root node to be a section carrying containerDatabase")
        }

        await controller.openMultiTableExportSheetForActiveDatabase()
        let presentation = try #require(controller.activeExportPresentation)
        #expect(presentation.targetLabel == "t05_dev")
        #expect(presentation.initialFormatIsSql)
        #expect(presentation.multiTables.map(\.objectName) == ["audit_logs", "customers", "orders"])
    }

    @MainActor
    @Test("MySQL focused tables section context menu populates multi-table export and SQL dump actions")
    func mysqlTablesSectionContextMenuExposesContainerDumpActions() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-mysql-section-menu-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let controller = try makeMySqlController(tempDir: tempDir)
        var exportedTarget: (String, String?)?
        var dumpedDatabase: String?
        var dumpedSchema: String?
        var dumpedContent: AppSqlDumpContent?
        let coordinator = makeSectionMenuCoordinator(
            roots: controller.treeRoots,
            onExport: { exportedTarget = ($0, $1) },
            onDump: { database, schema, content in
                dumpedDatabase = database
                dumpedSchema = schema
                dumpedContent = content
            }
        )

        let menu = NSMenu()
        coordinator.menuNeedsUpdate(menu)
        let titles = menu.items.map(\.title)
        #expect(titles.contains("批量导出多表 SQL…"))
        #expect(titles.contains("转储 SQL 文件"))

        let dumpSubmenu = try #require(menu.items.first { $0.title == "转储 SQL 文件" }?.submenu)
        #expect(dumpSubmenu.items.map(\.title) == ["结构与数据 (.sql)…", "仅结构 (.sql)…"])

        if let action = try #require(menu.items.first { $0.title == "批量导出多表 SQL…" }).action {
            _ = coordinator.perform(action)
        }
        #expect(exportedTarget?.0 == "t05_dev")
        #expect(exportedTarget?.1 == nil)

        if let action = try #require(dumpSubmenu.items.first { $0.title == "仅结构 (.sql)…" }).action {
            _ = coordinator.perform(action)
        }
        #expect(dumpedDatabase == "t05_dev")
        #expect(dumpedSchema == nil)
        #expect(dumpedContent == .structureOnly)
    }

    @MainActor
    private func makeSectionMenuCoordinator(
        roots: [ObjectTreeNode],
        onExport: @escaping (String, String?) -> Void,
        onDump: @escaping (String, String?, AppSqlDumpContent) -> Void
    ) -> ObjectBrowserOutlineView.Coordinator {
        let outlineView = ObjectBrowserOutlineView(
            rootNodes: roots,
            filterText: "",
            onExpandNode: { _ in },
            onOpenObject: { _ in },
            onExportContainerMultiTable: onExport,
            onQuickDumpContainerSql: onDump,
            onNewSqlForContext: { _, _ in },
            onRefreshNode: { _ in }
        )
        let coordinator = outlineView.makeCoordinator()
        let outline = StubClickedOutlineView(stubbedClickedRow: 0)
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("ObjectName"))
        outline.addTableColumn(column)
        outline.outlineTableColumn = column
        outline.dataSource = coordinator
        outline.delegate = coordinator
        coordinator.outlineView = outline
        outline.reloadData()
        return coordinator
    }

    @MainActor
    private func makeMySqlController(tempDir: URL) throws -> ConnectedWorkspaceController {
        let client = try EngineClient(dataDir: tempDir)
        let saved = try client.saveProfile(
            AppProfileDraft(
                name: "M5 MySQL Dev",
                groupName: "开发",
                environmentTag: .dev,
                safetyProfile: .standard,
                engineKind: .mysql,
                host: "127.0.0.1",
                port: 1,
                username: "root",
                defaultDatabase: "t05_dev",
                tlsPolicy: .disabled
            )
        )
        let controller = ConnectedWorkspaceController(profile: saved.profile, password: "", engine: client)
        let profile = saved.profile
        let objects: [AppObjectSummary] = [
            makeSummary(profile: profile, database: "t05_dev", type: .table, name: "orders", accessible: true),
            makeSummary(profile: profile, database: "t05_dev", type: .table, name: "audit_logs", accessible: true),
            makeSummary(profile: profile, database: "t05_dev", type: .table, name: "customers", accessible: true),
            makeSummary(profile: profile, database: "t05_dev", type: .table, name: "locked_tbl", accessible: false),
            makeSummary(profile: profile, database: "t05_dev", type: .view, name: "v_active_orders", accessible: true),
            makeSummary(profile: profile, database: "other_db", type: .table, name: "ignored_tbl", accessible: true),
        ]
        controller.activeDatabaseName = "t05_dev"
        controller.loadedObjectsCatalog = objects
        controller.activeDatabaseCachedObjects = objects.filter { $0.identity.database == "t05_dev" }
        controller.rebuildFocusedTreeFromCache()
        return controller
    }

    private func makeSummary(
        profile: AppConnectionProfile,
        database: String,
        type: AppObjectType,
        name: String,
        accessible: Bool
    ) -> AppObjectSummary {
        AppObjectSummary(
            identity: AppObjectIdentity(
                connectionId: profile.connectionId,
                configRevision: profile.configRevision,
                accountContext: "\(profile.username)@\(profile.host)",
                database: database,
                schema: nil,
                objectType: type,
                objectName: name
            ),
            estimatedRows: 10,
            comment: nil,
            isAccessible: accessible
        )
    }
}

@MainActor
private final class StubClickedOutlineView: NSOutlineView {
    private let stubbedRow: Int

    init(stubbedClickedRow: Int) {
        stubbedRow = stubbedClickedRow
        super.init(frame: NSRect(x: 0, y: 0, width: 240, height: 200))
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override var clickedRow: Int {
        stubbedRow
    }
}
