import AppKit
import SwiftUI

/// Three-section sidebar Queries panel (`收藏查询 / 已打开 / 最近本地文件`) with full-row hit targets
/// (`docs/sidebar-queries-history-design.md §4`).
public struct WorkspaceSidebarQueriesView: View {
    @Bindable public var controller: ConnectedWorkspaceController

    @State private var isFavoritesExpanded = true
    @State private var isOpenTabsExpanded = true
    @State private var isRecentFilesExpanded = true
    @State private var editingFavorite: SavedQuerySheetPayload?
    @State private var pendingDeleteFavorite: AppSavedQueryEntry?
    @State private var missingRecentFile: AppRecentSqlFileEntry?

    public init(controller: ConnectedWorkspaceController) {
        self.controller = controller
    }

    private var filteredOpenTabs: [SqlTabDocumentState] {
        let needle = controller.savedQuerySearchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let activeDb = controller.activeDatabaseName ?? ""
        return controller.sqlTabs.filter { tab in
            if controller.savedQueriesCurrentDbOnly, !activeDb.isEmpty, tab.databaseName != activeDb {
                return false
            }
            guard !needle.isEmpty else { return true }
            return tab.title.lowercased().contains(needle)
                || tab.databaseName.lowercased().contains(needle)
                || tab.sqlText.lowercased().contains(needle)
        }
    }

    private var filteredRecentFiles: [AppRecentSqlFileEntry] {
        let needle = controller.savedQuerySearchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !needle.isEmpty else { return controller.recentSqlFiles }
        return controller.recentSqlFiles.filter {
            $0.displayName.lowercased().contains(needle) || $0.filePath.lowercased().contains(needle)
        }
    }

    public var body: some View {
        VStack(spacing: 0) {
            searchHeader
            if controller.savedQueries.isEmpty, filteredOpenTabs.isEmpty, filteredRecentFiles.isEmpty {
                emptyState
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        favoritesSection
                        openTabsSection
                        if !filteredRecentFiles.isEmpty {
                            recentFilesSection
                        }
                    }
                    .padding(8)
                }
            }
        }
        .onAppear {
            controller.refreshSavedQueries()
            controller.refreshRecentSqlFiles()
        }
        .onChange(of: controller.savedQuerySearchText) { _, _ in controller.refreshSavedQueries() }
        .onChange(of: controller.savedQueriesCurrentDbOnly) { _, _ in controller.refreshSavedQueries() }
        .sheet(item: $editingFavorite) { payload in
            SavedQueryEditorSheet(
                existingId: payload.existingId,
                connectionId: controller.profile.connectionId,
                dialect: controller.profile.engineKind,
                availableDatabases: controller.discoveredDatabases.filter { !$0.isSystem }.map(\.name),
                initialTitle: payload.title,
                initialSql: payload.sqlText,
                initialDatabase: payload.databaseName,
                initialSchema: payload.schemaName,
                initialIsGlobal: payload.isGlobal,
                initialIsPinned: payload.isPinned,
                onSave: { draft in
                    _ = controller.upsertSavedQuery(draft, linkToTabId: payload.linkToTabId)
                    editingFavorite = nil
                },
                onCancel: { editingFavorite = nil }
            )
        }
        .alert(
            "删除收藏查询？",
            isPresented: Binding(
                get: { pendingDeleteFavorite != nil },
                set: { if !$0 { pendingDeleteFavorite = nil } }
            ),
            presenting: pendingDeleteFavorite
        ) { entry in
            Button("取消", role: .cancel) { pendingDeleteFavorite = nil }
            Button("删除收藏", role: .destructive) {
                controller.deleteSavedQuery(entry)
                pendingDeleteFavorite = nil
            }
        } message: { entry in
            Text("将从本机移除收藏「\(entry.title)」。若当前窗口已打开该收藏标签，标签会保留为普通草稿且不丢失代码。")
        }
        .alert(
            "找不到本地 SQL 文件",
            isPresented: Binding(
                get: { missingRecentFile != nil },
                set: { if !$0 { missingRecentFile = nil } }
            ),
            presenting: missingRecentFile
        ) { entry in
            Button("取消", role: .cancel) { missingRecentFile = nil }
            Button("从最近列表移除", role: .destructive) {
                controller.removeRecentSqlFile(entry)
                missingRecentFile = nil
            }
        } message: { entry in
            Text("文件「\(entry.filePath)」可能已被移动或删除。移除记录不会影响磁盘文件。")
        }
    }

    private var searchHeader: some View {
        HStack(spacing: 6) {
            HStack(spacing: 5) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 11))
                    .foregroundStyle(SemanticTokens.tertiaryText)
                TextField("过滤查询与收藏…", text: $controller.savedQuerySearchText)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12))
                if !controller.savedQuerySearchText.isEmpty {
                    Button {
                        controller.savedQuerySearchText = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 11))
                            .foregroundStyle(SemanticTokens.tertiaryText)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 7)
            .padding(.vertical, 4)
            .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 6))
            .overlay(
                RoundedRectangle(cornerRadius: 6)
                    .strokeBorder(SemanticTokens.separator.opacity(0.65), lineWidth: 0.5)
            )

            Menu {
                Toggle("仅当前库", isOn: $controller.savedQueriesCurrentDbOnly)
                Divider()
                Button("新建收藏查询…") { openCreateFavoriteFromActiveOrBlank() }
                Button("新建 SQL 标签 (⌘T)") { Task { await controller.openNewSqlTab() } }
                Button("打开本地 SQL 文件… (⌘O)") { Task { await controller.openLocalSqlFile() } }
            } label: {
                Image(systemName: "line.3.horizontal.decrease")
                    .font(.system(size: 11.5))
                    .foregroundStyle(
                        controller.savedQueriesCurrentDbOnly
                            ? SemanticTokens.environmentDev
                            : SemanticTokens.secondaryText
                    )
                    .frame(width: 22, height: 22)
                    .contentShape(Rectangle())
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .help("查询列表筛选与新建")
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
    }

    private var emptyState: some View {
        VStack(spacing: 8) {
            if !controller.savedQuerySearchText.isEmpty || controller.savedQueriesCurrentDbOnly {
                Text("未找到匹配的查询或收藏")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
                Button("清除过滤") {
                    controller.savedQuerySearchText = ""
                    controller.savedQueriesCurrentDbOnly = false
                }
                .controlSize(.small)
            } else {
                Text("暂无收藏或已打开的 SQL")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
                Button("新建 SQL 标签 (⌘T)") { Task { await controller.openNewSqlTab() } }
                    .controlSize(.small)
                Button("打开本地 SQL 文件 (⌘O)") { Task { await controller.openLocalSqlFile() } }
                    .controlSize(.small)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(.vertical, 24)
    }
}

private extension WorkspaceSidebarQueriesView {
    var favoritesSection: some View {
        VStack(alignment: .leading, spacing: 3) {
            SidebarSectionHeader(
                title: "收藏查询",
                count: controller.savedQueries.count,
                isExpanded: $isFavoritesExpanded,
                trailingAction: { openCreateFavoriteFromActiveOrBlank() },
                trailingHelp: "收藏当前查询或新建收藏"
            )
            if isFavoritesExpanded {
                if controller.savedQueries.isEmpty {
                    Text("点击 SQL 底栏 ★ 即可持久化收藏常用查询")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                } else {
                    ForEach(controller.savedQueries) { entry in
                        SavedQueryRowView(
                            entry: entry,
                            isActive: isFavoriteCurrentlyActive(entry),
                            onSelect: { Task { await controller.openSavedQuery(entry) } },
                            onOpenCopy: { Task { await controller.openSavedQuery(entry, forceNewCopy: true) } },
                            onEdit: { editingFavorite = SavedQuerySheetPayload(from: entry) },
                            onTogglePin: { controller.togglePinSavedQuery(entry) },
                            onCopySql: { copyToPasteboard(entry.sqlText) },
                            onDelete: { pendingDeleteFavorite = entry }
                        )
                    }
                }
            }
        }
    }

    var openTabsSection: some View {
        VStack(alignment: .leading, spacing: 3) {
            SidebarSectionHeader(
                title: "已打开",
                count: filteredOpenTabs.count,
                isExpanded: $isOpenTabsExpanded,
                trailingAction: { Task { await controller.openNewSqlTab() } },
                trailingHelp: "新建独立 SQL 标签 (⌘T)"
            )
            if isOpenTabsExpanded {
                if filteredOpenTabs.isEmpty {
                    Text("暂无已打开的 SQL 标签")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                } else {
                    ForEach(filteredOpenTabs) { sqlTab in
                        let tabId = "sql:\(sqlTab.id.uuidString)"
                        OpenSqlTabRowView(
                            sqlTab: sqlTab,
                            isSelected: controller.tabRegistry.activeTabId == tabId,
                            onSelect: { controller.tabRegistry.selectTab(id: tabId) },
                            onClose: { Task { await controller.requestCloseTab(id: tabId) } },
                            onCloseOthers: { Task { await controller.closeOtherTabs(keeping: tabId) } },
                            onSaveLocal: { controller.saveSqlTabToLocalFile(tabId: tabId) },
                            onFavorite: { openFavoriteSheet(for: sqlTab, tabId: tabId) }
                        )
                    }
                }
            }
        }
    }

    var recentFilesSection: some View {
        VStack(alignment: .leading, spacing: 3) {
            SidebarSectionHeader(
                title: "最近本地文件",
                count: filteredRecentFiles.count,
                isExpanded: $isRecentFilesExpanded
            )
            if isRecentFilesExpanded {
                ForEach(filteredRecentFiles) { entry in
                    RecentSqlFileRowView(
                        entry: entry,
                        onOpen: {
                            Task {
                                let opened = await controller.openRecentSqlFile(entry)
                                if !opened { missingRecentFile = entry }
                            }
                        },
                        onRevealInFinder: {
                            NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: entry.filePath)])
                        },
                        onImportAsFavorite: { importRecentFileAsFavorite(entry) },
                        onRemove: { controller.removeRecentSqlFile(entry) },
                        onClearAll: { controller.clearRecentSqlFiles() }
                    )
                }
            }
        }
    }

    func isFavoriteCurrentlyActive(_ entry: AppSavedQueryEntry) -> Bool {
        guard let active = controller.activeTab, case let .sql(state) = active else { return false }
        return state.linkedSavedQueryId == entry.savedQueryId
    }

    func openCreateFavoriteFromActiveOrBlank() {
        if let active = controller.activeTab, case let .sql(state) = active {
            openFavoriteSheet(for: state, tabId: active.id)
        } else {
            editingFavorite = SavedQuerySheetPayload(
                existingId: nil,
                title: "新收藏查询",
                sqlText: "",
                databaseName: controller.activeDatabaseName,
                schemaName: nil,
                isGlobal: false,
                isPinned: false,
                linkToTabId: nil
            )
        }
    }

    func openFavoriteSheet(for sqlTab: SqlTabDocumentState, tabId: String) {
        let existing = sqlTab.linkedSavedQueryId.flatMap { id in
            controller.savedQueries.first { $0.savedQueryId == id }
        }
        if let existing {
            editingFavorite = SavedQuerySheetPayload(
                existingId: existing.savedQueryId,
                title: existing.title,
                sqlText: sqlTab.sqlText,
                databaseName: existing.databaseName,
                schemaName: existing.schemaName,
                isGlobal: existing.isGlobalDialectScope,
                isPinned: existing.isPinned,
                linkToTabId: tabId
            )
        } else {
            let suggested = ConnectedWorkspaceController.suggestedFavoriteTitle(
                for: sqlTab.sqlText,
                fallback: sqlTab.title
            )
            editingFavorite = SavedQuerySheetPayload(
                existingId: nil,
                title: suggested,
                sqlText: sqlTab.sqlText,
                databaseName: sqlTab.databaseName.isEmpty ? controller.activeDatabaseName : sqlTab.databaseName,
                schemaName: sqlTab.searchPath,
                isGlobal: false,
                isPinned: false,
                linkToTabId: tabId
            )
        }
    }

    func importRecentFileAsFavorite(_ entry: AppRecentSqlFileEntry) {
        let url = URL(fileURLWithPath: entry.filePath)
        guard let content = try? String(contentsOf: url, encoding: .utf8) else {
            missingRecentFile = entry
            return
        }
        editingFavorite = SavedQuerySheetPayload(
            existingId: nil,
            title: url.deletingPathExtension().lastPathComponent,
            sqlText: content,
            databaseName: controller.activeDatabaseName,
            schemaName: nil,
            isGlobal: false,
            isPinned: false,
            linkToTabId: nil
        )
    }

    func copyToPasteboard(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }
}
