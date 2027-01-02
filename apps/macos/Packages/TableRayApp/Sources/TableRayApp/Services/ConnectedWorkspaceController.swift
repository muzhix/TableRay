import AppKit
import Foundation
import Observation

/// Manages a single connected workspace window: isolated `Metadata`, `Browse`, and per-SQL-tab `Query` sessions,
/// lazy object tree, unique table tabs, paginated browsing, lossless copy, history, and verification banners.
@MainActor
@Observable
public final class ConnectedWorkspaceController {
    public var profile: AppConnectionProfile
    public let engine: EngineClient
    let password: String
    let sshPassword: String?

    public var metadataSessionId: UInt64?
    public var browseSessionId: UInt64?
    public var capabilityMatrix: AppCapabilityMatrix?
    public var treeRoots: [ObjectTreeNode] = []
    public var treeFilterText: String = ""
    public var showOnlyTablesInSidebar: Bool = false
    public var discoveredDatabases: [AppDatabaseEntry] = []
    public var activeDatabaseName: String?
    public var activeDatabaseObjectCount: Int = 0
    public var loadedObjectsCatalog: [AppObjectSummary] = []
    var activeDatabaseCachedObjects: [AppObjectSummary] = []

    public var tabRegistry = UniqueTabRegistry()
    public var openVerifications: [AppVerificationItem] = []
    public var savedQueries: [AppSavedQueryEntry] = []
    public var recentSqlFiles: [AppRecentSqlFileEntry] = []
    public var savedQuerySearchText: String = ""
    public var savedQueriesCurrentDbOnly: Bool = false
    public var queryHistory: [AppQueryHistoryEntry] = []
    public var queryHistoryTotalCount: UInt64 = 0
    public var queryHistoryHasMore: Bool = false
    public var queryHistorySearchText: String = ""
    public var queryHistoryCurrentDbOnly: Bool = false
    public var queryHistoryStatusFilter: AppQueryHistoryStatusFilter = .all
    public var isSidebarVisible: Bool = true
    public var isInspectorOpen: Bool = false
    public var isQuickOpenPresented: Bool = false
    public var isHistoryPresented: Bool = false
    public var statusMessage: String?
    public var pendingRevisionUpdateBanner: String?
    public var pendingCloseDecision: (tabId: String?, decision: CloseProtectionDecision)?
    public private(set) var isClosing: Bool = false

    // M3 Controlled Editing, Verification Probe, Export & Task Center state
    public var activeCellEdit: ActiveCellEditTarget?
    public var pendingPastePreview: (tabId: String, analysis: PastePreviewAnalysis)?
    public var activeReviewPlan: (tabId: String, plan: AppRowChangePlan)?
    public var activeReviewError: String?
    public var isApplyingRowPlan: Bool = false
    public var activeConflictPresentation: ActiveConflictPresentation?
    public var activeExportPresentation: ActiveExportPresentation?
    public var isTaskCenterPresented: Bool = false
    public var taskJobs: [AppTaskJobRecord] = []
    public var taskReceipts: [String: [AppExecutionReceiptRecord]] = [:]
    public var attentionSummary: AppAttentionSummary = .idle
    public var activeProbeVerification: AppVerificationItem?
    public var activeProbeResult: AppVerificationProbeResult?
    public var isProbingVerification: Bool = false
    public var activeProbeError: String?
    public var activeTablePropertiesPresentation: ActiveTablePropertiesPresentation?
    public var isApplyingTableProperties: Bool = false
    public var tablePropertiesApplyError: String?

    // M4 CreateTable & CSV Import presentation state
    public var activeCreateTablePresentation: ActiveCreateTablePresentation?
    public var activeImportPresentation: ActiveImportPresentation?
    public var activeImportTaskId: String?

    var sqlCounter = 0

    public init(
        profile: AppConnectionProfile,
        password: String,
        sshPassword: String? = nil,
        engine: EngineClient
    ) {
        self.profile = profile
        self.password = password
        self.sshPassword = sshPassword
        self.engine = engine
    }

    public var activeTab: WorkspaceTabItem? {
        guard let id = tabRegistry.activeTabId else { return nil }
        return tabRegistry.tabs.first { $0.id == id }
    }

    public var sqlTabs: [SqlTabDocumentState] {
        tabRegistry.tabs.compactMap { item in
            if case let .sql(state) = item { return state }
            return nil
        }
    }

    public var activeConnectionVerifications: [AppVerificationItem] {
        openVerifications.filter { item in
            switch item.scope {
            case let .database(connId, _): connId == profile.connectionId
            case let .object(target): target.connectionId == profile.connectionId
            }
        }
    }

    public func markClosing() {
        isClosing = true
    }

    public func connectInitialSessions() async {
        guard !isClosing else { return }
        do {
            let metaHandle = try await engine.openSession(makeConnectRequest(purpose: .metadata))
            if isClosing {
                _ = try? await engine.closeSession(sessionId: metaHandle.sessionId)
                return
            }
            metadataSessionId = metaHandle.sessionId
            let browseHandle = try await engine.openSession(makeConnectRequest(purpose: .browse))
            if isClosing {
                _ = try? await engine.closeSession(sessionId: browseHandle.sessionId)
                await closeAllSessions()
                return
            }
            browseSessionId = browseHandle.sessionId
            capabilityMatrix = try await engine.inspectCapabilities(sessionId: metaHandle.sessionId)
            guard !isClosing else { return }
            await loadLazyRootTree()
            refreshVerificationsAndMenuBar()
            refreshTasksAndAttention()
            refreshSavedQueries()
            refreshRecentSqlFiles()
            refreshQueryHistory()
        } catch {
            if !isClosing {
                statusMessage = error.localizedDescription
            }
        }
    }

    public func disambiguatedTabTitle(for tab: WorkspaceTabItem) -> String {
        switch tab {
        case let .sql(state):
            return state.title
        case let .table(state):
            let sameNameCount = tabRegistry.tabs.reduce(into: 0) { count, item in
                if case let .table(other) = item, other.target.objectName == state.target.objectName {
                    count += 1
                }
            }
            if sameNameCount > 1 {
                if let schema = state.target.schema, !schema.isEmpty {
                    return "\(state.target.database).\(schema).\(state.target.objectName)"
                }
                return "\(state.target.database).\(state.target.objectName)"
            }
            return state.tabTitle
        }
    }

    public var pendingSchemaRefreshTabId: String?

    public func refreshActiveTab() async {
        guard let active = activeTab else {
            await loadLazyRootTree()
            return
        }
        switch active {
        case let .table(state):
            let tabId = "table:\(state.id)"
            if state.subViewMode == .data {
                await reloadTableTab(id: tabId)
            } else if state.schemaDraft.hasChanges {
                pendingSchemaRefreshTabId = tabId
            } else {
                await loadTableSchemaSnapshot(tabId: tabId, forceRefresh: true)
            }
        case .sql:
            await loadLazyRootTree()
        }
    }

    public func closeOtherTabs(keeping keepId: String) async {
        let otherIds = tabRegistry.tabs.map(\.id).filter { $0 != keepId }
        for otherId in otherIds {
            await requestCloseTab(id: otherId)
            if pendingCloseDecision != nil {
                break
            }
        }
    }

    func makeConnectRequest(
        purpose: AppSessionPurpose,
        databaseOverride: String? = nil
    ) -> AppSessionConnectRequest {
        AppSessionConnectRequest(
            connectionId: profile.connectionId,
            configRevision: profile.configRevision,
            engineKind: profile.engineKind,
            host: profile.host,
            port: profile.port,
            username: profile.username,
            password: password,
            database: databaseOverride ?? profile.defaultDatabase,
            schema: nil,
            tlsPolicy: profile.tlsPolicy,
            sshPolicy: profile.sshPolicy,
            sshPassword: sshPassword,
            safetyProfile: profile.safetyProfile,
            purpose: purpose
        )
    }
}

public extension ConnectedWorkspaceController {
    // --- Unique Table Tabs & Stable-Key Pagination ---

    func openTable(_ summary: AppObjectSummary) async {
        let (tabId, alreadyOpen) = tabRegistry.openOrFocusTable(summary.identity)
        if !alreadyOpen {
            await reloadTableTab(id: tabId)
        }
    }

    func reloadTableTab(id: String) async {
        guard let browseId = browseSessionId,
              let item = tabRegistry.tabs.first(where: { $0.id == id }),
              case let .table(tabState) = item
        else { return }

        if !tabState.rows.isEmpty {
            tabRegistry.updateTableTab(id: id) { $0.displayState = .loadingRetainingPrevious }
        }

        let spec = AppBrowseSpec(
            target: tabState.target,
            filters: tabState.filters,
            sorts: tabState.sorts,
            pageSize: tabState.pageSize,
            pageOffset: tabState.pageOffset
        )

        do {
            let page = try await engine.browseTable(sessionId: browseId, spec: spec)
            tabRegistry.updateTableTab(id: id) { state in
                state.columns = page.columns
                state.rows = page.rows
                state.pkColumns = page.pkColumns
                state.stability = page.stability
                state.hasNext = page.hasNext
                state.hasPrev = page.hasPrev
                state.pageOffset = page.pageOffset
                state.sessionTz = page.sessionTz
                state.displayState = page.rows.isEmpty ? .empty : .normal
                state.selectedRowIndex = page.rows.isEmpty ? nil : 0
                state.loadedFullValues.removeAll()
                state.committedReadbackFailureDetail = nil
            }
            await probeTableEditCapability(tabId: id)
            statusMessage = nil
        } catch let err as AppEngineError {
            tabRegistry.updateTableTab(id: id) { state in
                switch err.category {
                case .permission: state.displayState = .permissionDenied(detail: err.uiDetail)
                default: state.displayState = .disconnected(detail: err.uiDetail)
                }
            }
            statusMessage = err.uiDetail
        } catch {
            tabRegistry.updateTableTab(id: id) { $0.displayState = .disconnected(detail: error.localizedDescription) }
            statusMessage = error.localizedDescription
        }
    }

    /// Pulls and caches the complete raw `AppTypedValue` for an `Unloaded` cell on demand.
    func fetchFullCellValue(tabId: String, rowIndex: Int, column: AppColumnMeta) async -> AppTypedValue? {
        guard let browseId = browseSessionId,
              let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              rowIndex >= 0, rowIndex < state.rows.count
        else { return nil }

        let cacheKey = "\(rowIndex):\(column.ordinal)"
        if let cached = state.loadedFullValues[cacheKey] {
            return cached
        }
        let row = state.rows[rowIndex]
        let baseValue = Int(column.ordinal) < row.values.count ? row.values[Int(column.ordinal)] : .null
        guard baseValue.isUnloaded, !state.pkColumns.isEmpty else {
            return baseValue
        }
        let pkValues: [AppNamedTypedValue] = state.pkColumns.compactMap { pkName in
            guard let colMeta = state.columns.first(where: { $0.name == pkName }) else { return nil }
            return AppNamedTypedValue(columnName: pkName, value: row.values[Int(colMeta.ordinal)])
        }
        let rowId = AppRowIdentity(target: state.target, pkValues: pkValues)
        guard let full = try? await engine.fetchCellFullValue(
            sessionId: browseId,
            rowId: rowId,
            columnName: column.name
        ) else {
            return baseValue
        }
        tabRegistry.updateTableTab(id: tabId) { $0.loadedFullValues[cacheKey] = full }
        return full
    }

    /// Losslessly copies the selected cell to `NSPasteboard`, pulling the complete raw value first if `Unloaded`.
    func copySelectedCellLosslessly(tabId: String, rowOverride: Int? = nil, columnOverride: Int? = nil) async {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let rowIdx = rowOverride ?? state.selectedRowIndex,
              rowIdx >= 0, rowIdx < state.rows.count
        else { return }
        let colIdx = columnOverride ?? state.selectedColumnIndex
        guard colIdx >= 0, colIdx < state.columns.count else { return }

        let column = state.columns[colIdx]
        let value = await fetchFullCellValue(tabId: tabId, rowIndex: rowIdx, column: column)
            ?? state.rows[rowIdx].values[Int(column.ordinal)]

        let rawText = LosslessClipboardFormatter.rawCopyString(for: value)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(rawText, forType: .string)
        statusMessage = "已精确复制原始值（\(rawText.count) 字符）"
    }
}
