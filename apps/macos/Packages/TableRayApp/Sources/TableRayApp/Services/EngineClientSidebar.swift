import Foundation
import TableRayBridge

/// Sidebar Queries (saved queries + recent local `.sql` files) & History search/management APIs on `EngineClient`.
public extension EngineClient {
    func searchQueryHistory(
        connectionId: String,
        databaseFilter: String? = nil,
        statusFilter: AppQueryHistoryStatusFilter = .all,
        searchText: String? = nil,
        limit: UInt32 = 100,
        offset: UInt32 = 0
    ) throws -> AppQueryHistoryPage {
        do {
            let page = try handle.searchQueryHistory(
                connectionId: connectionId,
                databaseFilter: databaseFilter,
                statusFilter: statusFilter.engineKey,
                searchText: searchText,
                limit: limit,
                offset: offset
            )
            return AppQueryHistoryPage(
                entries: page.entries.map(Self.mapQueryHistoryEntry),
                totalCount: page.totalCount,
                hasMore: page.hasMore
            )
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func deleteQueryHistoryEntry(historyId: String) throws {
        do {
            try handle.deleteQueryHistoryEntry(historyId: historyId)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    @discardableResult
    func clearQueryHistory(connectionId: String) throws -> UInt64 {
        do {
            return try handle.clearQueryHistory(connectionId: connectionId)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func listSavedQueries(
        connectionId: String,
        engineKind: AppEngineKind,
        searchText: String? = nil,
        databaseFilter: String? = nil
    ) throws -> [AppSavedQueryEntry] {
        do {
            return try handle.listSavedQueries(
                connectionId: connectionId,
                engineKind: EngineBridgeMapper.toFfiEngineKind(engineKind),
                searchText: searchText,
                databaseFilter: databaseFilter
            ).map(Self.mapSavedQueryEntry)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    @discardableResult
    func upsertSavedQuery(_ draft: AppSavedQueryDraft) throws -> AppSavedQueryEntry {
        do {
            let ffiDraft = FfiSavedQueryDraft(
                savedQueryId: draft.savedQueryId,
                connectionId: draft.connectionId,
                engineKind: draft.engineKind.map(EngineBridgeMapper.toFfiEngineKind),
                title: draft.title,
                databaseName: draft.databaseName,
                schemaName: draft.schemaName,
                sqlText: draft.sqlText,
                folderName: draft.folderName,
                isPinned: draft.isPinned
            )
            let saved = try handle.upsertSavedQuery(draft: ffiDraft)
            return Self.mapSavedQueryEntry(saved)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func touchSavedQueryOpened(savedQueryId: String) throws {
        do {
            try handle.touchSavedQueryOpened(savedQueryId: savedQueryId)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func deleteSavedQuery(savedQueryId: String) throws {
        do {
            try handle.deleteSavedQuery(savedQueryId: savedQueryId)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func listRecentSqlFiles(connectionId: String, limit: UInt32 = 10) throws -> [AppRecentSqlFileEntry] {
        do {
            return try handle.listRecentSqlFiles(connectionId: connectionId, limit: limit).map {
                AppRecentSqlFileEntry(
                    recentFileId: $0.recentFileId,
                    connectionId: $0.connectionId,
                    filePath: $0.filePath,
                    displayName: $0.displayName,
                    lastOpenedAt: $0.lastOpenedAt
                )
            }
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    @discardableResult
    func recordRecentSqlFile(
        connectionId: String,
        filePath: String,
        displayName: String
    ) throws -> AppRecentSqlFileEntry {
        do {
            let rec = try handle.recordRecentSqlFile(
                connectionId: connectionId,
                filePath: filePath,
                displayName: displayName
            )
            return AppRecentSqlFileEntry(
                recentFileId: rec.recentFileId,
                connectionId: rec.connectionId,
                filePath: rec.filePath,
                displayName: rec.displayName,
                lastOpenedAt: rec.lastOpenedAt
            )
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func removeRecentSqlFile(recentFileId: String) throws {
        do {
            try handle.removeRecentSqlFile(recentFileId: recentFileId)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func clearRecentSqlFiles(connectionId: String) throws {
        do {
            try handle.clearRecentSqlFiles(connectionId: connectionId)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    static func mapQueryHistoryEntry(_ item: FfiQueryHistoryEntry) -> AppQueryHistoryEntry {
        AppQueryHistoryEntry(
            historyId: item.historyId,
            connectionId: item.connectionId,
            databaseName: item.databaseName,
            schemaName: item.schemaName,
            sqlText: item.sqlText,
            executionStatus: item.executionStatus,
            durationMs: item.durationMs,
            rowCount: item.rowCount,
            errorSummary: item.errorSummary,
            verificationId: item.verificationId,
            executedAt: item.executedAt
        )
    }

    private static func mapSavedQueryEntry(_ item: FfiSavedQueryEntry) -> AppSavedQueryEntry {
        AppSavedQueryEntry(
            savedQueryId: item.savedQueryId,
            connectionId: item.connectionId,
            engineKind: item.engineKind.map(EngineBridgeMapper.fromFfiEngineKind),
            title: item.title,
            databaseName: item.databaseName,
            schemaName: item.schemaName,
            sqlText: item.sqlText,
            folderName: item.folderName,
            isPinned: item.isPinned,
            createdAt: item.createdAt,
            updatedAt: item.updatedAt,
            lastOpenedAt: item.lastOpenedAt
        )
    }
}
