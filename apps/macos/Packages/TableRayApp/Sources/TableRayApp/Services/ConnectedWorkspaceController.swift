import AppKit
import Foundation
import Observation

/// Manages a single connected workspace window: isolated `Metadata`, `Browse`, and per-SQL-tab `Query` sessions,
/// lazy object tree, unique table tabs, paginated browsing, lossless copy, history, and verification banners.
@MainActor
@Observable
public final class ConnectedWorkspaceController {
    public let profile: AppConnectionProfile
    public let engine: EngineClient
    let password: String

    public var metadataSessionId: UInt64?
    public var browseSessionId: UInt64?
    public var capabilityMatrix: AppCapabilityMatrix?
    public var treeRoots: [ObjectTreeNode] = []
    public var treeFilterText: String = ""
    public var discoveredDatabases: [AppDatabaseEntry] = []
    public var activeDatabaseName: String?
    public var tabRegistry = UniqueTabRegistry()
    public var openVerifications: [AppVerificationItem] = []
    public var queryHistory: [AppQueryHistoryEntry] = []
    public var isSidebarVisible: Bool = true
    public var isInspectorOpen: Bool = false
    public var isQuickOpenPresented: Bool = false
    public var isHistoryPresented: Bool = false
    public var statusMessage: String?
    public var pendingCloseDecision: (tabId: String?, decision: CloseProtectionDecision)?

    var sqlCounter = 0

    public init(profile: AppConnectionProfile, password: String, engine: EngineClient) {
        self.profile = profile
        self.password = password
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

    public func connectInitialSessions() async {
        do {
            let metaHandle = try await engine.openSession(makeConnectRequest(purpose: .metadata))
            metadataSessionId = metaHandle.sessionId
            let browseHandle = try await engine.openSession(makeConnectRequest(purpose: .browse))
            browseSessionId = browseHandle.sessionId
            capabilityMatrix = try await engine.inspectCapabilities(sessionId: metaHandle.sessionId)
            await loadLazyRootTree()
            refreshVerificationsAndMenuBar()
            refreshQueryHistory()
        } catch {
            statusMessage = error.localizedDescription
        }
    }

    public func loadLazyRootTree() async {
        guard let metaId = metadataSessionId else { return }
        do {
            let databases = try await engine.listDatabases(sessionId: metaId)
            discoveredDatabases = databases
            if activeDatabaseName == nil {
                activeDatabaseName = resolveInitialActiveDatabase(from: databases)
            }
            let dbNodes = databases.map { dbEntry in
                ObjectTreeNode(
                    id: "db:\(dbEntry.name)",
                    kind: .database(dbEntry),
                    children: [ObjectTreeNode(id: "ph:\(dbEntry.name)", kind: .placeholder("展开以延迟加载…"))],
                    isLoaded: false
                )
            }
            let currentSection = ObjectTreeNode(
                id: "sec:databases",
                kind: .section(title: "数据库（按需展开）"),
                children: dbNodes,
                isLoaded: true
            )
            treeRoots = [currentSection]

            if let targetDb = activeDatabaseName {
                let match = dbNodes.first { node in
                    if case let .database(entry) = node.kind { return entry.name == targetDb }
                    return false
                }
                if let match {
                    await expandTreeNode(match)
                }
            }
        } catch {
            statusMessage = error.localizedDescription
        }
    }

    public func selectActiveDatabase(_ database: String) async {
        activeDatabaseName = database
        await loadLazyRootTree()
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

    public func refreshActiveTab() async {
        guard let active = activeTab else {
            await loadLazyRootTree()
            return
        }
        switch active {
        case let .table(state):
            await reloadTableTab(id: "table:\(state.id)")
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

    func resolveInitialActiveDatabase(from databases: [AppDatabaseEntry]) -> String? {
        if let defDb = profile.defaultDatabase, !defDb.isEmpty {
            let hasDefault = databases.contains { $0.name == defDb && $0.accessible }
            if hasDefault {
                return defDb
            }
        }
        if let firstUser = databases.first(where: { !$0.isSystem && $0.accessible }) {
            return firstUser.name
        }
        return databases.first(where: \.accessible)?.name
    }

    public func expandTreeNode(_ node: ObjectTreeNode) async {
        guard let metaId = metadataSessionId else { return }
        switch node.kind {
        case let .database(dbEntry):
            await expandDatabaseNode(node, database: dbEntry.name, sessionId: metaId)
        case let .schema(database, schemaEntry):
            await expandSchemaNode(node, database: database, schema: schemaEntry.name, sessionId: metaId)
        case .section, .object, .placeholder:
            break
        }
        treeRoots = Array(treeRoots)
    }

    private func expandDatabaseNode(_ node: ObjectTreeNode, database: String, sessionId: UInt64) async {
        do {
            if profile.dialect == .postgres17 {
                let schemas = try await engine.listSchemas(sessionId: sessionId, database: database)
                let userSchemas = schemas.filter { !$0.isSystem }
                let schemaNodes = userSchemas.map { schema in
                    ObjectTreeNode(
                        id: "schema:\(database):\(schema.name)",
                        kind: .schema(database: database, entry: schema),
                        children: [
                            ObjectTreeNode(id: "ph:\(database):\(schema.name)", kind: .placeholder("展开以加载对象…")),
                        ],
                        isLoaded: false
                    )
                }
                node.children = schemaNodes
                node.isLoaded = true
                if let defNode = schemaNodes.first(where: {
                    if case let .schema(_, entry) = $0.kind { return entry.isDefault }
                    return false
                }) {
                    await expandSchemaNode(defNode, database: database, schema: "public", sessionId: sessionId)
                }
            } else {
                let objects = try await engine.listObjects(
                    sessionId: sessionId,
                    connectionId: profile.connectionId,
                    configRevision: profile.configRevision,
                    database: database,
                    schema: nil
                )
                node.children = makeObjectNodes(objects)
                node.isLoaded = true
            }
        } catch {
            node.children = [ObjectTreeNode(id: "err:\(database)", kind: .placeholder("无权限或加载失败"))]
            node.isLoaded = true
            statusMessage = error.localizedDescription
        }
    }

    private func expandSchemaNode(
        _ node: ObjectTreeNode,
        database: String,
        schema: String,
        sessionId: UInt64
    ) async {
        do {
            let objects = try await engine.listObjects(
                sessionId: sessionId,
                connectionId: profile.connectionId,
                configRevision: profile.configRevision,
                database: database,
                schema: schema
            )
            node.children = makeObjectNodes(objects)
            node.isLoaded = true
        } catch {
            node.children = [ObjectTreeNode(id: "err:\(database):\(schema)", kind: .placeholder("无权限或加载失败"))]
            node.isLoaded = true
            statusMessage = error.localizedDescription
        }
    }

    private func makeObjectNodes(_ objects: [AppObjectSummary]) -> [ObjectTreeNode] {
        if objects.isEmpty {
            return [ObjectTreeNode(id: "empty:\(UUID().uuidString)", kind: .placeholder("无对象"))]
        }
        return objects.map { ObjectTreeNode(id: "obj:\($0.id)", kind: .object($0), isLoaded: true) }
    }

    func makeConnectRequest(
        purpose: AppSessionPurpose,
        databaseOverride: String? = nil
    ) -> AppSessionConnectRequest {
        AppSessionConnectRequest(
            connectionId: profile.connectionId,
            configRevision: profile.configRevision,
            dialect: profile.dialect,
            host: profile.host,
            port: profile.port,
            username: profile.username,
            password: password,
            database: databaseOverride ?? profile.defaultDatabase,
            schema: nil,
            tlsPolicy: profile.tlsPolicy,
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
            }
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

    /// Losslessly copies the selected cell to `NSPasteboard`, pulling the complete raw value first if `Unloaded`.
    func copySelectedCellLosslessly(tabId: String) async {
        guard let browseId = browseSessionId,
              let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let rowIdx = state.selectedRowIndex,
              rowIdx < state.rows.count,
              state.selectedColumnIndex < state.columns.count
        else { return }

        let column = state.columns[state.selectedColumnIndex]
        let row = state.rows[rowIdx]
        var value = row.values[Int(column.ordinal)]

        if value.isUnloaded, !state.pkColumns.isEmpty {
            let pkValues: [AppNamedTypedValue] = state.pkColumns.compactMap { pkName in
                guard let colMeta = state.columns.first(where: { $0.name == pkName }) else { return nil }
                return AppNamedTypedValue(columnName: pkName, value: row.values[Int(colMeta.ordinal)])
            }
            let rowId = AppRowIdentity(target: state.target, pkValues: pkValues)
            if let full = try? await engine.fetchCellFullValue(
                sessionId: browseId,
                rowId: rowId,
                columnName: column.name
            ) {
                value = full
            }
        }

        let rawText = LosslessClipboardFormatter.rawCopyString(for: value)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(rawText, forType: .string)
        statusMessage = "已精确复制原始值（\(rawText.count) 字符）"
    }
}
