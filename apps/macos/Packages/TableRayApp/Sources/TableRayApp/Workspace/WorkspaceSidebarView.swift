import AppKit
import SwiftUI

/// Three-segment navigation sidebar (`对象 / 查询 / 历史`) focused on the active database
/// (`docs/workspace-ui-redesign.md §4.3`, `docs/sidebar-queries-history-design.md`).
public enum WorkspaceSidebarTab: String, CaseIterable, Identifiable {
    case objects = "对象"
    case queries = "查询"
    case history = "历史"

    public var id: String { rawValue }
}

public struct WorkspaceSidebarView: View {
    @Bindable public var controller: ConnectedWorkspaceController
    @Binding public var selectedTab: WorkspaceSidebarTab

    @State private var showClearHistoryConfirmation = false

    public init(
        controller: ConnectedWorkspaceController,
        selectedTab: Binding<WorkspaceSidebarTab>
    ) {
        self.controller = controller
        _selectedTab = selectedTab
    }

    public var body: some View {
        VStack(spacing: 0) {
            segmentBar
            Divider()
            switch selectedTab {
            case .objects:
                objectsContent
            case .queries:
                WorkspaceSidebarQueriesView(controller: controller)
            case .history:
                WorkspaceSidebarHistoryView(controller: controller)
            }
            Divider()
            sidebarFooter
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(SemanticTokens.sidebarBackground)
        .onChange(of: selectedTab) { _, newTab in
            switch newTab {
            case .objects:
                break
            case .queries:
                controller.refreshSavedQueries()
                controller.refreshRecentSqlFiles()
            case .history:
                controller.refreshQueryHistoryPage(resetPagination: true)
            }
        }
        .alert(
            "清空「\(controller.profile.name)」的本地查询历史？",
            isPresented: $showClearHistoryConfirmation
        ) {
            Button("取消", role: .cancel) {}
            Button("清空历史", role: .destructive) {
                controller.clearCurrentConnectionHistory()
            }
        } message: {
            Text(
                "将永久删除本机保存的 \(controller.queryHistoryTotalCount) 条历史记录。此操作不影响数据库数据，也不会删除「查询」中的收藏查询。"
            )
        }
    }

    private var segmentBar: some View {
        HStack(spacing: 2) {
            ForEach(WorkspaceSidebarTab.allCases) { tab in
                SidebarSegmentButton(
                    title: tab.rawValue,
                    isSelected: selectedTab == tab,
                    action: { selectedTab = tab }
                )
            }
        }
        .padding(2)
        .background(SemanticTokens.chromeBarBackground, in: RoundedRectangle(cornerRadius: 7))
        .padding(.horizontal, 8)
        .frame(height: 32)
    }

    private var objectsContent: some View {
        VStack(spacing: 0) {
            searchHeader
            ObjectBrowserOutlineView(
                rootNodes: controller.treeRoots,
                filterText: controller.treeFilterText,
                onExpandNode: { node in
                    Task { await controller.expandTreeNode(node) }
                },
                onOpenObject: { summary in
                    Task { await controller.openTable(summary) }
                },
                onDesignTable: { summary in
                    Task { await controller.openTableInStructureMode(summary) }
                },
                onEditTableProperties: { summary in
                    Task { await controller.openTablePropertiesSheet(for: summary.identity) }
                },
                onCreateTable: { database, schema in
                    controller.openCreateTableSheet(database: database, schema: schema)
                },
                onImportCsv: { summary in
                    Task { await controller.openImportWizardSheet(for: summary.identity) }
                },
                onExportTable: { summary in
                    controller.openExportSheet(forTable: summary)
                },
                onQuickDumpTableSql: { summary, content in
                    controller.quickDumpTableSql(summary: summary, content: content)
                },
                onExportContainerMultiTable: { database, schema in
                    Task { await controller.openMultiTableExportSheet(database: database, schema: schema) }
                },
                onQuickDumpContainerSql: { database, schema, content in
                    Task { await controller.quickDumpContainerSql(database: database, schema: schema, content: content)
                    }
                },
                onCompareWithOtherEnv: { database, schema, tableName in
                    AppRuntime.shared.openSchemaCompare(
                        sourceConnectionId: controller.profile.connectionId,
                        database: database,
                        schema: schema,
                        tableName: tableName
                    )
                },
                onNewSqlForContext: { database, schema in
                    Task { await controller.openNewSqlTab(database: database, schema: schema) }
                },
                onRefreshNode: { node in
                    node.isLoaded = false
                    Task { await controller.expandTreeNode(node) }
                }
            )
        }
    }

    private var searchHeader: some View {
        HStack(spacing: 6) {
            HStack(spacing: 5) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 11))
                    .foregroundStyle(SemanticTokens.tertiaryText)
                TextField("过滤对象…", text: $controller.treeFilterText)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12))
                if !controller.treeFilterText.isEmpty {
                    Button {
                        controller.treeFilterText = ""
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
                Toggle("仅显示表", isOn: $controller.showOnlyTablesInSidebar)
                Divider()
                Button("刷新当前库对象") {
                    Task { await controller.loadLazyRootTree() }
                }
            } label: {
                Image(systemName: "line.3.horizontal.decrease")
                    .font(.system(size: 11.5))
                    .foregroundStyle(
                        controller.showOnlyTablesInSidebar
                            ? SemanticTokens.interactiveAccent
                            : SemanticTokens.secondaryText
                    )
                    .frame(width: 22, height: 22)
                    .contentShape(Rectangle())
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .help("对象树过滤选项")
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .onChange(of: controller.showOnlyTablesInSidebar) { _, _ in
            controller.rebuildFocusedTreeFromCache()
        }
    }
}

private extension WorkspaceSidebarView {
    var sidebarFooter: some View {
        HStack(spacing: 6) {
            if selectedTab == .history {
                historyFooterActions
            } else {
                defaultFooterActions
            }

            Spacer()

            Text(verbatim: footerCountText)
                .font(SemanticTokens.footerMetricFont)
                .foregroundStyle(SemanticTokens.tertiaryText)
        }
        .padding(.horizontal, 8)
        .frame(height: SemanticTokens.bottomBarHeight)
    }

    var defaultFooterActions: some View {
        HStack(spacing: 6) {
            Menu {
                Button("新建表…") {
                    controller.openCreateTableSheet()
                }
                if let activeDb = controller.activeDatabaseName, !activeDb.isEmpty {
                    Button("批量导出「\(activeDb)」多表 SQL…") {
                        Task { await controller.openMultiTableExportSheetForActiveDatabase() }
                    }
                    Menu("转储「\(activeDb)」SQL 文件") {
                        Button("结构与数据 (.sql)…") {
                            Task { await controller.quickDumpActiveDatabaseSql(content: .structureAndData) }
                        }
                        Button("仅结构 (.sql)…") {
                            Task { await controller.quickDumpActiveDatabaseSql(content: .structureOnly) }
                        }
                    }
                }
                Divider()
                Button("新建独立 SQL 标签 (⌘T)") {
                    Task { await controller.openNewSqlTab() }
                }
                Button("打开本地 SQL 文件… (⌘O)") {
                    Task { await controller.openLocalSqlFile() }
                }
                if !controller.discoveredDatabases.isEmpty {
                    Divider()
                    Menu("切换当前数据库") {
                        ForEach(controller.discoveredDatabases.filter { !$0.isSystem }) { dbEntry in
                            Button(dbEntry.name) {
                                Task { await controller.selectActiveDatabase(dbEntry.name) }
                            }
                            .disabled(!dbEntry.accessible)
                        }
                    }
                }
            } label: {
                Image(systemName: "plus")
                    .font(.system(size: 11.5, weight: .medium))
                    .frame(width: 22, height: 22)
                    .contentShape(Rectangle())
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .help("新建查询或切换库")

            Button {
                if selectedTab == .queries {
                    controller.refreshSavedQueries()
                    controller.refreshRecentSqlFiles()
                } else {
                    Task { await controller.loadLazyRootTree() }
                }
            } label: {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: 11))
                    .frame(width: 22, height: 22)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .foregroundStyle(SemanticTokens.secondaryText)
            .help("刷新当前侧栏")
        }
    }

    var historyFooterActions: some View {
        HStack(spacing: 6) {
            Button {
                controller.refreshQueryHistoryPage(resetPagination: true)
            } label: {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: 11))
                    .frame(width: 22, height: 22)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .foregroundStyle(SemanticTokens.secondaryText)
            .help("刷新本地查询历史")

            Button {
                showClearHistoryConfirmation = true
            } label: {
                Image(systemName: "trash")
                    .font(.system(size: 11))
                    .frame(width: 22, height: 22)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .foregroundStyle(SemanticTokens.secondaryText)
            .disabled(controller.queryHistory.isEmpty && controller.queryHistoryTotalCount == 0)
            .help("清空当前连接的本地历史")
        }
    }

    var footerCountText: String {
        switch selectedTab {
        case .objects:
            "\(controller.activeDatabaseObjectCount) 个对象"
        case .queries:
            "\(controller.savedQueries.count) 收藏 · \(controller.sqlTabs.count) 已打开"
        case .history:
            "\(controller.queryHistoryTotalCount) 条记录"
        }
    }
}

private struct SidebarSegmentButton: View {
    let title: String
    let isSelected: Bool
    let action: () -> Void

    @State private var isHovering = false

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(SemanticTokens.sidebarSegmentFont)
                .foregroundStyle(isSelected ? SemanticTokens.primaryText : SemanticTokens.secondaryText)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .frame(height: 24)
                .background(backgroundFill, in: RoundedRectangle(cornerRadius: 6))
                .overlay(
                    RoundedRectangle(cornerRadius: 6)
                        .strokeBorder(
                            isSelected ? SemanticTokens.borderSubtle : Color.clear,
                            lineWidth: 0.5
                        )
                )
                .shadow(color: isSelected ? SemanticTokens.elevatedShadowColor : .clear, radius: 1, y: 0.5)
                .contentShape(RoundedRectangle(cornerRadius: 6))
        }
        .buttonStyle(.plain)
        .onHover { isHovering = $0 }
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }

    private var backgroundFill: Color {
        if isSelected { return SemanticTokens.elevatedCardSurface }
        return isHovering ? SemanticTokens.subtleSurface : Color.clear
    }
}
