import AppKit
import Foundation

/// Sidebar Queries (persistent saved queries + recent local `.sql` files) and History search/management
/// for `ConnectedWorkspaceController` (`docs/sidebar-queries-history-design.md`).
public extension ConnectedWorkspaceController {
    // MARK: - Saved Queries

    func refreshSavedQueries() {
        let dbFilter = savedQueriesCurrentDbOnly ? activeDatabaseName : nil
        savedQueries = (try? engine.listSavedQueries(
            connectionId: profile.connectionId,
            engineKind: profile.engineKind,
            searchText: savedQuerySearchText.isEmpty ? nil : savedQuerySearchText,
            databaseFilter: dbFilter
        )) ?? []
    }

    @discardableResult
    func upsertSavedQuery(
        _ draft: AppSavedQueryDraft,
        linkToTabId: String? = nil
    ) -> AppSavedQueryEntry? {
        do {
            let saved = try engine.upsertSavedQuery(draft)
            if let tabId = linkToTabId {
                tabRegistry.updateSqlTab(id: tabId) { tab in
                    tab.linkedSavedQueryId = saved.savedQueryId
                    if tab.fileURL == nil {
                        tab.title = saved.title
                        tab.savedDiskText = tab.sqlText
                    }
                }
            }
            refreshSavedQueries()
            return saved
        } catch {
            statusMessage = error.localizedDescription
            return nil
        }
    }

    func togglePinSavedQuery(_ entry: AppSavedQueryEntry) {
        let draft = AppSavedQueryDraft(
            savedQueryId: entry.savedQueryId,
            connectionId: entry.connectionId,
            engineKind: entry.engineKind,
            title: entry.title,
            databaseName: entry.databaseName,
            schemaName: entry.schemaName,
            sqlText: entry.sqlText,
            folderName: entry.folderName,
            isPinned: !entry.isPinned
        )
        _ = upsertSavedQuery(draft)
    }

    func deleteSavedQuery(_ entry: AppSavedQueryEntry) {
        do {
            try engine.deleteSavedQuery(savedQueryId: entry.savedQueryId)
            // Keep any open SQL tab alive as a regular draft; never silently close or drop code.
            for tab in sqlTabs where tab.linkedSavedQueryId == entry.savedQueryId {
                tabRegistry.updateSqlTab(id: "sql:\(tab.id.uuidString)") { state in
                    state.linkedSavedQueryId = nil
                }
            }
            refreshSavedQueries()
        } catch {
            statusMessage = error.localizedDescription
        }
    }

    /// Opens a saved query in an isolated SQL tab (or focuses the already-linked tab).
    /// NEVER auto-executes SQL (`docs/sidebar-queries-history-design.md §4.3`).
    @discardableResult
    func openSavedQuery(_ entry: AppSavedQueryEntry, forceNewCopy: Bool = false) async -> String {
        if !forceNewCopy {
            if let existing = sqlTabs.first(where: { $0.linkedSavedQueryId == entry.savedQueryId }) {
                let tabId = "sql:\(existing.id.uuidString)"
                tabRegistry.selectTab(id: tabId)
                try? engine.touchSavedQueryOpened(savedQueryId: entry.savedQueryId)
                return tabId
            }
        }

        let fallbackDb = activeDatabaseName ?? profile.defaultDatabase ?? ""
        var resolvedDb = fallbackDb
        var dbFallbackNotice: String?
        if let savedDb = entry.databaseName, !savedDb.isEmpty {
            let knownDbs = discoveredDatabases
            if knownDbs.isEmpty || knownDbs.contains(where: { $0.name == savedDb && $0.accessible }) {
                resolvedDb = savedDb
            } else {
                dbFallbackNotice = "收藏原目标库 \(savedDb) 不可用，已使用当前库 \(fallbackDb.isEmpty ? "默认会话" : fallbackDb)"
            }
        }

        let tabTitle = forceNewCopy ? "\(entry.title) 副本" : entry.title
        var sqlTab = SqlTabDocumentState(
            title: tabTitle,
            databaseName: resolvedDb,
            searchPath: entry.schemaName,
            initialSql: entry.sqlText,
            linkedSavedQueryId: forceNewCopy ? nil : entry.savedQueryId
        )
        sqlTab.statusMessage = dbFallbackNotice
        do {
            let handle = try await engine.openSession(
                makeConnectRequest(purpose: .query, databaseOverride: resolvedDb.isEmpty ? nil : resolvedDb)
            )
            if isClosing {
                _ = try? await engine.closeSession(sessionId: handle.sessionId)
                return ""
            }
            sqlTab.sessionId = handle.sessionId
        } catch {
            sqlTab.statusMessage = error.localizedDescription
        }
        guard !isClosing else { return "" }
        let tabId = tabRegistry.appendSqlTab(sqlTab)
        try? engine.touchSavedQueryOpened(savedQueryId: entry.savedQueryId)
        return tabId
    }

    static func suggestedFavoriteTitle(for sqlText: String, fallback: String) -> String {
        let lines = sqlText
            .components(separatedBy: .newlines)
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        guard let first = lines.first else { return fallback }
        var candidate = first
        if candidate.hasPrefix("--") {
            candidate = String(candidate.dropFirst(2)).trimmingCharacters(in: .whitespaces)
        }
        if candidate.isEmpty { return fallback }
        if candidate.count > 32 {
            return String(candidate.prefix(32)) + "…"
        }
        return candidate
    }

    // MARK: - Recent Local SQL Files

    func refreshRecentSqlFiles() {
        recentSqlFiles = (try? engine.listRecentSqlFiles(connectionId: profile.connectionId, limit: 10)) ?? []
    }

    func recordRecentFile(url: URL) {
        let standardized = url.standardizedFileURL
        _ = try? engine.recordRecentSqlFile(
            connectionId: profile.connectionId,
            filePath: standardized.path,
            displayName: standardized.lastPathComponent
        )
        refreshRecentSqlFiles()
    }

    /// Returns `false` when the referenced local file no longer exists on disk.
    func openRecentSqlFile(_ entry: AppRecentSqlFileEntry) async -> Bool {
        guard FileManager.default.fileExists(atPath: entry.filePath) else {
            return false
        }
        _ = await openSqlTabFromLocalFile(url: URL(fileURLWithPath: entry.filePath))
        return true
    }

    func removeRecentSqlFile(_ entry: AppRecentSqlFileEntry) {
        try? engine.removeRecentSqlFile(recentFileId: entry.recentFileId)
        refreshRecentSqlFiles()
    }

    func clearRecentSqlFiles() {
        try? engine.clearRecentSqlFiles(connectionId: profile.connectionId)
        refreshRecentSqlFiles()
    }

    // MARK: - Query History Search & Management

    func refreshQueryHistoryPage(resetPagination: Bool = true) {
        let dbFilter = queryHistoryCurrentDbOnly ? activeDatabaseName : nil
        let offset: UInt32 = resetPagination ? 0 : UInt32(queryHistory.count)
        do {
            let page = try engine.searchQueryHistory(
                connectionId: profile.connectionId,
                databaseFilter: dbFilter,
                statusFilter: queryHistoryStatusFilter,
                searchText: queryHistorySearchText.isEmpty ? nil : queryHistorySearchText,
                limit: 100,
                offset: offset
            )
            if resetPagination {
                queryHistory = page.entries
            } else {
                queryHistory.append(contentsOf: page.entries)
            }
            queryHistoryTotalCount = page.totalCount
            queryHistoryHasMore = page.hasMore
        } catch {
            if resetPagination {
                queryHistory = []
                queryHistoryTotalCount = 0
                queryHistoryHasMore = false
            }
        }
    }

    func deleteQueryHistoryEntry(_ entry: AppQueryHistoryEntry) {
        do {
            try engine.deleteQueryHistoryEntry(historyId: entry.historyId)
            queryHistory.removeAll { $0.historyId == entry.historyId }
            if queryHistoryTotalCount > 0 {
                queryHistoryTotalCount -= 1
            }
        } catch {
            statusMessage = error.localizedDescription
        }
    }

    func clearCurrentConnectionHistory() {
        do {
            _ = try engine.clearQueryHistory(connectionId: profile.connectionId)
            queryHistory = []
            queryHistoryTotalCount = 0
            queryHistoryHasMore = false
        } catch {
            statusMessage = error.localizedDescription
        }
    }

    /// Inserts SQL into the active SQL tab (at cursor/selection if non-empty, or appended cleanly).
    @discardableResult
    func insertSqlIntoActiveSqlTab(_ sql: String) -> Bool {
        guard let active = activeTab, case let .sql(state) = active else {
            return false
        }
        let tabId = active.id
        let trimmedInsert = sql.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedInsert.isEmpty else { return false }
        tabRegistry.updateSqlTab(id: tabId) { tab in
            if tab.sqlText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                tab.sqlText = trimmedInsert
            } else {
                let separator = tab.sqlText.hasSuffix("\n") ? "\n" : "\n\n"
                tab.sqlText += separator + trimmedInsert
            }
        }
        return true
    }
}
