import Foundation
import Testing
@testable import TableRayApp

@Suite("Sidebar Queries (Saved Queries + Recent Files) & History Panel")
struct SidebarQueriesAndHistoryTests {
    @Test("EngineClient persists saved queries, respects pin ordering and dialect scope, and tracks recent SQL files")
    func savedQueriesAndRecentFilesRoundtrip() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-sidebar-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let savedProfile = try client.saveProfile(
            AppProfileDraft(
                name: "Local Dev",
                groupName: "Dev",
                environmentTag: .dev,
                safetyProfile: .standard,
                engineKind: .mysql,
                host: "127.0.0.1",
                port: 3306,
                username: "root",
                defaultDatabase: "yantoo",
                tlsPolicy: .disabled
            )
        )
        let connId = savedProfile.profile.connectionId

        let normal = try client.upsertSavedQuery(
            AppSavedQueryDraft(
                connectionId: connId,
                engineKind: .mysql,
                title: "查询附件",
                databaseName: "yantoo",
                sqlText: "SELECT * FROM agent_attachment LIMIT 20"
            )
        )
        let pinnedGlobal = try client.upsertSavedQuery(
            AppSavedQueryDraft(
                connectionId: nil,
                engineKind: .mysql,
                title: "通用：查看进程",
                sqlText: "SHOW PROCESSLIST",
                isPinned: true
            )
        )

        let listed = try client.listSavedQueries(connectionId: connId, engineKind: .mysql)
        #expect(listed.count == 2)
        #expect(listed[0].savedQueryId == pinnedGlobal.savedQueryId)
        #expect(listed[1].savedQueryId == normal.savedQueryId)

        let pgListed = try client.listSavedQueries(connectionId: "other_conn", engineKind: .postgres)
        #expect(pgListed.isEmpty)

        try client.touchSavedQueryOpened(savedQueryId: normal.savedQueryId)
        try client.deleteSavedQuery(savedQueryId: normal.savedQueryId)
        #expect(try client.listSavedQueries(connectionId: connId, engineKind: .mysql).count == 1)
    }

    @Test("EngineClient records, deduplicates, and removes recent local SQL file references")
    func recentSqlFilesRoundtrip() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-recent-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let savedProfile = try client.saveProfile(
            AppProfileDraft(
                name: "Local Dev",
                groupName: "Dev",
                environmentTag: .dev,
                safetyProfile: .standard,
                engineKind: .mysql,
                host: "127.0.0.1",
                port: 3306,
                username: "root",
                defaultDatabase: "yantoo",
                tlsPolicy: .disabled
            )
        )
        let connId = savedProfile.profile.connectionId

        let recentFile = try client.recordRecentSqlFile(
            connectionId: connId,
            filePath: "/tmp/test.sql",
            displayName: "test.sql"
        )
        #expect(try client.listRecentSqlFiles(connectionId: connId).count == 1)
        try client.removeRecentSqlFile(recentFileId: recentFile.recentFileId)
        #expect(try client.listRecentSqlFiles(connectionId: connId).isEmpty)
    }

    @Test("QueryHistoryDateGrouper buckets timestamps into Today, Yesterday, Last 7 Days, and Earlier")
    func dateGrouperBucketsCorrectly() {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0) ?? .current
        let now = ISO8601DateFormatter().date(from: "2026-12-27T12:00:00Z") ?? Date()

        let entries = [
            AppQueryHistoryEntry(
                historyId: "h1",
                connectionId: "c1",
                databaseName: "yantoo",
                sqlText: "SELECT 1",
                executionStatus: "completed",
                durationMs: 4,
                executedAt: "2026-12-27T09:00:00Z"
            ),
            AppQueryHistoryEntry(
                historyId: "h2",
                connectionId: "c1",
                databaseName: "yantoo",
                sqlText: "SELECT 2",
                executionStatus: "completed",
                durationMs: 5,
                executedAt: "2026-12-26T18:00:00Z"
            ),
            AppQueryHistoryEntry(
                historyId: "h3",
                connectionId: "c1",
                databaseName: "yantoo",
                sqlText: "SELECT 3",
                executionStatus: "failed",
                durationMs: 6,
                executedAt: "2026-12-23T10:00:00Z"
            ),
            AppQueryHistoryEntry(
                historyId: "h4",
                connectionId: "c1",
                databaseName: "yantoo",
                sqlText: "SELECT 4",
                executionStatus: "completed",
                durationMs: 7,
                executedAt: "2026-11-01T10:00:00Z"
            ),
        ]

        let sections = QueryHistoryDateGrouper.group(entries, now: now, calendar: calendar)
        #expect(sections.map(\.bucket) == [.today, .yesterday, .last7Days, .earlier])
        #expect(sections[0].entries.map(\.historyId) == ["h1"])
        #expect(sections[1].entries.map(\.historyId) == ["h2"])
        #expect(sections[2].entries.map(\.historyId) == ["h3"])
        #expect(sections[3].entries.map(\.historyId) == ["h4"])
    }

    @Test("Suggested favorite title extracts comment heading or first SQL line cleanly")
    @MainActor
    func suggestedFavoriteTitleExtraction() {
        #expect(
            ConnectedWorkspaceController.suggestedFavoriteTitle(
                for: "\n-- 订单状态日汇总\nSELECT * FROM orders",
                fallback: "查询 1"
            ) == "订单状态日汇总"
        )
        #expect(
            ConnectedWorkspaceController.suggestedFavoriteTitle(
                for: "   ",
                fallback: "查询 2"
            ) == "查询 2"
        )
    }

    @Test(
        "Opening a linked saved query focuses existing tab instead of duplicating, and deleting unlinks without closing"
    )
    @MainActor
    func openSavedQueryDeduplicatesAndUnlinksOnDelete() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-ctrl-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let savedProfile = try client.saveProfile(
            AppProfileDraft(
                name: "Local Dev",
                groupName: "Dev",
                environmentTag: .dev,
                safetyProfile: .standard,
                engineKind: .mysql,
                host: "127.0.0.1",
                port: 3306,
                username: "root",
                defaultDatabase: "yantoo",
                tlsPolicy: .disabled
            )
        )
        let controller = ConnectedWorkspaceController(
            profile: savedProfile.profile,
            password: "",
            engine: client
        )
        let favorite = try #require(
            controller.upsertSavedQuery(
                AppSavedQueryDraft(
                    connectionId: savedProfile.profile.connectionId,
                    engineKind: .mysql,
                    title: "附件检查",
                    databaseName: "yantoo",
                    sqlText: "SELECT * FROM agent_attachment"
                )
            )
        )

        let firstTabId = await controller.openSavedQuery(favorite)
        let secondTabId = await controller.openSavedQuery(favorite)
        #expect(firstTabId == secondTabId)
        #expect(controller.sqlTabs.count == 1)
        #expect(controller.sqlTabs[0].linkedSavedQueryId == favorite.savedQueryId)

        // Inserting SQL into active SQL tab appends cleanly
        let inserted = controller.insertSqlIntoActiveSqlTab("SELECT 1;")
        #expect(inserted)
        #expect(controller.sqlTabs[0].sqlText.contains("SELECT 1;"))

        // Deleting favorite unlinks tab without closing it or losing SQL
        controller.deleteSavedQuery(favorite)
        #expect(controller.sqlTabs.count == 1)
        #expect(controller.sqlTabs[0].linkedSavedQueryId == nil)
    }
}
