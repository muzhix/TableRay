import Foundation

/// Action required before closing a SQL tab, workspace window, or quitting the app (`DESIGN.md §6.2`).
public enum CloseProtectionDecision: Sendable, Equatable {
    case allowImmediateClose
    case requireTransactionRollback(tabTitle: String, txState: AppTransactionState)
    case requireUnsavedSqlDecision(tabTitle: String)
    case requireEditDraftDecision(tabTitle: String, modifiedRowCount: Int)
    case requireSchemaDraftDecision(tabTitle: String, changeSummary: String)
}

/// Pure, unit-testable close protection guard enforcing zero silent commits and zero silent drops.
public enum CloseProtectionGuard {
    public static func evaluateTableTabClose(
        tabTitle: String,
        editDraft: TableEditDraft,
        schemaDraft: TableSchemaDraftState = TableSchemaDraftState()
    ) -> CloseProtectionDecision {
        if editDraft.hasChanges {
            return .requireEditDraftDecision(
                tabTitle: tabTitle,
                modifiedRowCount: editDraft.affectedRowCount
            )
        }
        if schemaDraft.hasChanges {
            return .requireSchemaDraftDecision(
                tabTitle: tabTitle,
                changeSummary: schemaDraft.summaryText
            )
        }
        return .allowImmediateClose
    }

    public static func evaluateSqlTabClose(
        tabTitle: String,
        transactionState: AppTransactionState,
        isDirtyLocalFile: Bool
    ) -> CloseProtectionDecision {
        if transactionState.isActiveOrAborted {
            return .requireTransactionRollback(tabTitle: tabTitle, txState: transactionState)
        }
        if isDirtyLocalFile {
            return .requireUnsavedSqlDecision(tabTitle: tabTitle)
        }
        return .allowImmediateClose
    }

    public static func evaluateWindowOrAppClose(
        sqlTabs: [SqlTabDocumentState],
        tableTabs: [TableTabDocumentState] = []
    ) -> CloseProtectionDecision {
        if let activeTx = sqlTabs.first(where: { $0.transactionState.isActiveOrAborted }) {
            return .requireTransactionRollback(
                tabTitle: activeTx.title,
                txState: activeTx.transactionState
            )
        }
        if let dirtyRowTable = tableTabs.first(where: { $0.editDraft.hasChanges }) {
            return .requireEditDraftDecision(
                tabTitle: dirtyRowTable.tabTitle,
                modifiedRowCount: dirtyRowTable.editDraft.affectedRowCount
            )
        }
        if let dirtySchemaTable = tableTabs.first(where: { $0.schemaDraft.hasChanges }) {
            return .requireSchemaDraftDecision(
                tabTitle: dirtySchemaTable.tabTitle,
                changeSummary: dirtySchemaTable.schemaDraft.summaryText
            )
        }
        if let dirty = sqlTabs.first(where: { $0.isDirty }) {
            return .requireUnsavedSqlDecision(tabTitle: dirty.title)
        }
        return .allowImmediateClose
    }
}

/// Lossless raw text formatter used when copying cell values to clipboard (`T01` exact copy contract).
public enum LosslessClipboardFormatter {
    public static func rawCopyString(for value: AppTypedValue) -> String {
        switch value {
        case .null: "NULL"
        case .emptyString: ""
        case .dbDefault: "DEFAULT"
        case let .int64(val): String(val)
        case let .uint64(val): String(val)
        case let .decimal(raw, _): raw
        case let .text(str): str
        default: rawRichCopyString(for: value)
        }
    }

    private static func rawRichCopyString(for value: AppTypedValue) -> String {
        switch value {
        case let .temporal(raw, _, _): raw
        case let .blob(bytes, _): bytes.map { String(format: "%02x", $0) }.joined()
        case let .unknown(rawBytes, _):
            String(data: rawBytes, encoding: .utf8)
                ?? rawBytes.map { String(format: "%02x", $0) }.joined()
        case let .unloaded(_, preview):
            preview ?? ""
        default: ""
        }
    }
}

/// Sub-view mode for a unique table document tab (`DESIGN.md §4.1`, unified 3-grid switcher).
public enum TableSubViewMode: String, Sendable, CaseIterable, Identifiable {
    case data = "数据"
    case structure = "结构"
    case indexes = "索引"

    public var id: String { rawValue }
}

/// State of a single unique table document tab within a connection workspace window (`blueprint.md §9.1`).
public struct TableTabDocumentState: Sendable, Identifiable {
    public var id: String
    public var target: AppObjectIdentity
    public var subViewMode: TableSubViewMode = .data
    public var isFilterBarVisible: Bool = false
    public var columns: [AppColumnMeta] = []
    public var rows: [AppTypedRow] = []
    public var pkColumns: [String] = []
    public var stability: AppPaginationStability?
    public var filters: [AppFilterCondition] = []
    public var sorts: [AppSortSpec] = []
    public var hiddenColumns: Set<String> = []
    public var columnWidths: [String: CGFloat] = [:]
    public var pageSize: UInt32 = 100
    public var pageOffset: UInt64 = 0
    public var hasNext: Bool = false
    public var hasPrev: Bool = false
    public var sessionTz: String = "UTC"
    public var displayState: GridDisplayState = .normal
    public var selectedRowIndex: Int?
    public var selectedRowIndexes: Set<Int> = []
    public var selectedColumnIndex: Int = 0
    public var loadedFullValues: [String: AppTypedValue] = [:]
    public var editCapability: AppTableEditCapability?
    public var editDraft = TableEditDraft()
    public var committedReadbackFailureDetail: String?
    public var isChangePreviewDrawerOpen: Bool = false
    public var changePreviewPlan: AppRowChangePlan?
    public var changePreviewError: String?
    public var isRefreshingChangePreview: Bool = false

    // Schema / Index / DDL Designer state (`docs/schema-designer-design.md`,
    // `docs/schema-views-unification-redesign.md`)
    public var schemaSnapshot: AppTableSchemaSnapshot?
    public var isLoadingSchema: Bool = false
    public var schemaLoadError: String?
    public var schemaDraft = TableSchemaDraftState()
    public var schemaUndoStack: [TableSchemaDraftState] = []
    public var ddlPreviewPlan: AppSingleTableDdlPlan?
    public var ddlPreviewError: String?
    public var isDdlPreviewPopoverOpen: Bool = false
    public var isDdlPopoverOpen: Bool = false
    public var externalSchemaNotice: String?
    public var isStructureFilterVisible: Bool = false
    public var structureFilterText: String = ""
    public var isIndexFilterVisible: Bool = false
    public var indexFilterText: String = ""
    public var selectedStructureRowIndex: Int?
    public var selectedStructureColumnIndex: Int = 1
    public var selectedIndexRowIndex: Int?
    public var selectedIndexColumnIndex: Int = 1
    public var isApplyingDdl: Bool = false
    public var ddlApplyMessage: String?

    public var tabTitle: String {
        if let schema = target.schema, !schema.isEmpty {
            return "\(schema).\(target.objectName)"
        }
        return target.objectName
    }

    public init(target: AppObjectIdentity) {
        id = target.id
        self.target = target
    }
}

/// State of an isolated SQL query tab owning its own `Query` physical session (`blueprint.md §5.1`).
public struct SqlTabDocumentState: Sendable, Identifiable {
    public let id: UUID
    public var title: String
    public var sqlText: String
    public var savedDiskText: String
    public var fileURL: URL?
    public var linkedSavedQueryId: String?
    public var sessionId: UInt64?
    public var databaseName: String
    public var searchPath: String?
    public var transactionState: AppTransactionState = .autoCommit
    public var disconnectedTransactionLost: Bool = false
    public var isRunning: Bool = false
    public var selectionUTF16Range = NSRange(location: 0, length: 0)
    public var lastReport: AppMultiResultExecutionReport?
    public var lastScriptReport: AppScriptRunReport?
    public var showingScriptReport: Bool = false
    public var activeResultSetIndex: UInt32 = 0
    public var selectedResultRowIndex: Int?
    public var selectedResultRowIndexes: Set<Int> = []
    public var selectedResultColumnIndex: Int = 0
    public var isResultPaneExpanded: Bool = false
    public var jumpTarget: SqlJumpTarget?
    public var statusMessage: String?

    public var isDirty: Bool {
        sqlText != savedDiskText
    }

    public init(
        id: UUID = UUID(),
        title: String,
        databaseName: String,
        searchPath: String? = nil,
        initialSql: String = "",
        fileURL: URL? = nil,
        linkedSavedQueryId: String? = nil
    ) {
        self.id = id
        self.title = title
        sqlText = initialSql
        savedDiskText = initialSql
        self.fileURL = fileURL
        self.linkedSavedQueryId = linkedSavedQueryId
        self.databaseName = databaseName
        self.searchPath = searchPath
    }
}

/// Tagged union representing a single tab in a single-connection workspace window.
public enum WorkspaceTabItem: Sendable, Identifiable {
    case table(TableTabDocumentState)
    case sql(SqlTabDocumentState)

    public var id: String {
        switch self {
        case let .table(tab): "table:\(tab.id)"
        case let .sql(tab): "sql:\(tab.id.uuidString)"
        }
    }

    public var title: String {
        switch self {
        case let .table(tab):
            (tab.editDraft.hasChanges || tab.schemaDraft.hasChanges) ? "\(tab.tabTitle) •" : tab.tabTitle
        case let .sql(tab): tab.isDirty ? "\(tab.title) •" : tab.title
        }
    }
}

/// Enforces `blueprint.md §9.1`: within one workspace window, every `AppObjectIdentity` maps to at most one table tab.
public struct UniqueTabRegistry: Sendable {
    public private(set) var tabs: [WorkspaceTabItem] = []
    public private(set) var activeTabId: String?

    public init() {}

    /// Opens or focuses the unique table tab for `target`, preserving existing filters/scroll when already open.
    @discardableResult
    public mutating func openOrFocusTable(_ target: AppObjectIdentity) -> (tabId: String, wasAlreadyOpen: Bool) {
        let candidateId = "table:\(target.id)"
        if tabs.contains(where: { $0.id == candidateId }) {
            activeTabId = candidateId
            return (candidateId, true)
        }
        let tab = TableTabDocumentState(target: target)
        tabs.append(.table(tab))
        activeTabId = candidateId
        return (candidateId, false)
    }

    @discardableResult
    public mutating func appendSqlTab(_ sqlTab: SqlTabDocumentState) -> String {
        let item = WorkspaceTabItem.sql(sqlTab)
        tabs.append(item)
        activeTabId = item.id
        return item.id
    }

    public mutating func selectTab(id: String) {
        if tabs.contains(where: { $0.id == id }) {
            activeTabId = id
        }
    }

    public mutating func updateTableTab(id: String, _ mutate: (inout TableTabDocumentState) -> Void) {
        guard let idx = tabs.firstIndex(where: { $0.id == id }) else { return }
        if case var .table(state) = tabs[idx] {
            mutate(&state)
            tabs[idx] = .table(state)
        }
    }

    /// Updates an open table tab's identity in place after a table rename DDL succeeds.
    @discardableResult
    public mutating func renameTableTab(oldTabId: String, newTarget: AppObjectIdentity) -> String {
        let newTabId = "table:\(newTarget.id)"
        guard let idx = tabs.firstIndex(where: { $0.id == oldTabId }) else { return newTabId }
        if case var .table(state) = tabs[idx] {
            state.id = newTarget.id
            state.target = newTarget
            tabs[idx] = .table(state)
            if activeTabId == oldTabId {
                activeTabId = newTabId
            }
        }
        return newTabId
    }

    public mutating func updateSqlTab(id: String, _ mutate: (inout SqlTabDocumentState) -> Void) {
        guard let idx = tabs.firstIndex(where: { $0.id == id }) else { return }
        if case var .sql(state) = tabs[idx] {
            mutate(&state)
            tabs[idx] = .sql(state)
        }
    }

    public mutating func removeTab(id: String) {
        guard let idx = tabs.firstIndex(where: { $0.id == id }) else { return }
        tabs.remove(at: idx)
        if activeTabId == id {
            activeTabId = tabs.last?.id
        }
    }
}
