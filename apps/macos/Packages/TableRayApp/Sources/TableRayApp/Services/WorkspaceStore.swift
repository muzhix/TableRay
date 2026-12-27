import Foundation
import Observation

/// Deterministic `⌘K` ranking: current connection -> recent -> other authorized environments.
public enum QuickOpenRanker {
    public static func rank(
        entries: [WorkspaceObjectEntry],
        currentConnectionId: String?,
        query: String
    ) -> [WorkspaceObjectEntry] {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let filtered = entries.filter { entry in
            guard !trimmed.isEmpty else { return true }
            let parts = [
                entry.environmentTag.name,
                entry.connectionName,
                entry.identity.database,
                entry.identity.schema ?? "",
                entry.identity.objectName,
            ]
            return parts.joined(separator: " ").lowercased().contains(trimmed)
        }
        return filtered.sorted { lhs, rhs in
            let lhsRank = bucketRank(lhs, currentConnectionId: currentConnectionId)
            let rhsRank = bucketRank(rhs, currentConnectionId: currentConnectionId)
            if lhsRank != rhsRank {
                return lhsRank < rhsRank
            }
            return lhs.disambiguatedTitle < rhs.disambiguatedTitle
        }
    }

    /// Preserves the user's keyboard selection across background metadata refreshes (DESIGN.md §6.1).
    public static func preservedSelectionId(
        previousSelectedId: String?,
        updatedRankedEntries: [WorkspaceObjectEntry]
    ) -> String? {
        if let prev = previousSelectedId, updatedRankedEntries.contains(where: { $0.id == prev }) {
            return prev
        }
        return updatedRankedEntries.first?.id
    }

    private static func bucketRank(
        _ entry: WorkspaceObjectEntry,
        currentConnectionId: String?
    ) -> Int {
        if let currentConnectionId, entry.identity.connectionId == currentConnectionId {
            return 0
        }
        if entry.isRecent {
            return 1
        }
        return 2
    }
}

/// Transient UI state for a single TableRay workspace window.
@MainActor
@Observable
public final class WorkspaceStore {
    public var catalog: [WorkspaceObjectEntry] = []
    public var activeEntry: WorkspaceObjectEntry?
    public var columns: [AppColumnMeta] = []
    public var rows: [AppTypedRow] = []
    public var selectedRowIndex: Int?
    public var selectedColumnIndex: Int = 0
    public var savedScrollOrigin: CGPoint = .zero

    public var isInspectorOpen: Bool = false
    public var inspectorSearchText: String = ""
    public var loadedFullValues: [String: AppTypedValue] = [:]
    public var loadingFullCellKey: String?
    public var gridFocusRestoreToken: UInt64 = 0

    public var isQuickOpenPresented: Bool = false
    public var quickOpenQuery: String = ""
    public var quickOpenSelectedId: String?
    public var isEditingText: Bool = false

    public var runState: AppRunState = .completed
    public var displayState: GridDisplayState = .normal
    public var firstBatchLatencyMs: Double = 0
    public var sessionTz: String = "UTC"
    public var statusMessage: String?

    private var source: any GridSessionSource

    public init(source: any GridSessionSource) {
        self.source = source
    }

    public var isDemoSource: Bool { source.isDemoSource }

    public var isRunInFlight: Bool {
        switch runState {
        case .queued, .running, .streaming, .cancelRequested: true
        default: false
        }
    }

    public var focusContext: CommandFocusContext {
        CommandFocusContext(
            isEditingText: isEditingText,
            hasActiveObject: activeEntry != nil,
            hasSelectedCell: selectedRowIndex != nil && !rows.isEmpty,
            isRunInFlight: isRunInFlight,
            isQuickOpenPresented: isQuickOpenPresented,
            isInspectorOpen: isInspectorOpen,
            hasSavableLocalFile: false
        )
    }

    public var rankedQuickOpenEntries: [WorkspaceObjectEntry] {
        QuickOpenRanker.rank(
            entries: catalog,
            currentConnectionId: activeEntry?.identity.connectionId,
            query: quickOpenQuery
        )
    }

    public func switchSource(_ newSource: any GridSessionSource) async {
        await source.closeAllSessions()
        source = newSource
        loadedFullValues.removeAll()
        await loadCatalog(selectFirstIfEmpty: true)
    }

    public func loadCatalog(selectFirstIfEmpty: Bool = true) async {
        let fetched = await source.catalogEntries()
        catalog = fetched
        let ranked = rankedQuickOpenEntries
        quickOpenSelectedId = QuickOpenRanker.preservedSelectionId(
            previousSelectedId: quickOpenSelectedId,
            updatedRankedEntries: ranked
        )
        if selectFirstIfEmpty, activeEntry == nil, let first = fetched.first {
            await openObject(first)
        }
    }

    public func openObject(
        _ entry: WorkspaceObjectEntry,
        simulatedOverride: GridDisplayState? = nil
    ) async {
        isQuickOpenPresented = false
        activeEntry = entry
        runState = .running
        if !rows.isEmpty {
            displayState = .loadingRetainingPrevious
        }
        loadedFullValues.removeAll()

        do {
            let result = try await source.loadTable(
                entry: entry,
                simulatedOverride: simulatedOverride
            )
            columns = result.columns
            rows = result.rows
            runState = result.runState
            displayState = result.displayState
            firstBatchLatencyMs = result.firstBatchLatencyMs
            sessionTz = result.sessionTz
            if !rows.isEmpty {
                selectedRowIndex = 0
                selectedColumnIndex = 0
            } else {
                selectedRowIndex = nil
            }
            statusMessage = nil
        } catch {
            runState = .failed
            displayState = .disconnected(detail: error.localizedDescription)
            statusMessage = error.localizedDescription
        }
    }

    public func presentQuickOpen() {
        isQuickOpenPresented = true
        quickOpenSelectedId = QuickOpenRanker.preservedSelectionId(
            previousSelectedId: quickOpenSelectedId,
            updatedRankedEntries: rankedQuickOpenEntries
        )
    }

    /// Toggles the right-hand Row Inspector (`Space` only when grid is NOT in text editing mode).
    @discardableResult
    public func toggleRowInspector() -> Bool {
        let descriptor = CommandRegistry.resolve(.toggleRowInspector, context: focusContext)
        guard descriptor.isEnabled else { return false }
        isInspectorOpen.toggle()
        if !isInspectorOpen {
            inspectorSearchText = ""
            gridFocusRestoreToken &+= 1
        }
        return true
    }

    /// Strictly layered `Esc` dismissal (DESIGN.md §6.1):
    /// 1. Quick Open -> 2. Inspector search text -> 3. Row Inspector (restoring grid cell focus).
    @discardableResult
    public func dismissTopLayer() -> Bool {
        if isQuickOpenPresented {
            isQuickOpenPresented = false
            gridFocusRestoreToken &+= 1
            return true
        }
        if isInspectorOpen, !inspectorSearchText.isEmpty {
            inspectorSearchText = ""
            return true
        }
        if isInspectorOpen {
            isInspectorOpen = false
            gridFocusRestoreToken &+= 1
            return true
        }
        return false
    }

    public func loadFullValueIfNeeded(rowIndex: Int, column: AppColumnMeta) async -> AppTypedValue? {
        guard let entry = activeEntry,
              rowIndex >= 0,
              rowIndex < rows.count
        else { return nil }

        let key = cellCacheKey(rowIndex: rowIndex, columnOrdinal: column.ordinal)
        if let cached = loadedFullValues[key] {
            return cached
        }
        let row = rows[rowIndex]
        let colIndex = Int(column.ordinal)
        guard colIndex < row.values.count else { return nil }
        let current = row.values[colIndex]
        guard current.isUnloaded else { return current }

        loadingFullCellKey = key
        defer {
            if loadingFullCellKey == key {
                loadingFullCellKey = nil
            }
        }
        do {
            let full = try await source.fetchFullValue(entry: entry, row: row, column: column)
            loadedFullValues[key] = full
            return full
        } catch {
            statusMessage = error.localizedDescription
            return nil
        }
    }

    public func cancelActiveRun() async {
        guard isRunInFlight else { return }
        runState = .cancelRequested
        statusMessage = "正在请求停止…"
        await source.cancelActiveRun()
    }

    public func cellCacheKey(rowIndex: Int, columnOrdinal: UInt32) -> String {
        "\(rowIndex):\(columnOrdinal)"
    }
}
