import AppKit
import SwiftUI

/// Three-segment navigation sidebar (`对象 / 查询 / 历史`) focused on the active database
/// (`docs/workspace-ui-redesign.md §4.3`).
public enum WorkspaceSidebarTab: String, CaseIterable, Identifiable {
    case objects = "对象"
    case queries = "查询"
    case history = "历史"

    public var id: String { rawValue }
}

public struct WorkspaceSidebarView: View {
    @Bindable public var controller: ConnectedWorkspaceController
    @Binding public var selectedTab: WorkspaceSidebarTab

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
                queriesContent
            case .history:
                historyContent
            }
            Divider()
            sidebarFooter
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(SemanticTokens.sidebarBackground)
        .onChange(of: selectedTab) { _, newTab in
            if newTab == .history {
                controller.refreshQueryHistory()
            }
        }
    }

    private var segmentBar: some View {
        HStack(spacing: 2) {
            ForEach(WorkspaceSidebarTab.allCases) { tab in
                let isSelected = selectedTab == tab
                Button {
                    selectedTab = tab
                } label: {
                    Text(tab.rawValue)
                        .font(SemanticTokens.sidebarSegmentFont)
                        .foregroundStyle(isSelected ? SemanticTokens.primaryText : SemanticTokens.secondaryText)
                        .frame(maxWidth: .infinity)
                        .frame(height: 24)
                        .background(
                            isSelected ? SemanticTokens.textBackground : Color.clear,
                            in: RoundedRectangle(cornerRadius: 6)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 6)
                                .strokeBorder(
                                    isSelected ? SemanticTokens.separator.opacity(0.55) : Color.clear,
                                    lineWidth: 0.5
                                )
                        )
                        .shadow(color: isSelected ? Color.black.opacity(0.05) : .clear, radius: 1, y: 0.5)
                }
                .buttonStyle(.plain)
            }
        }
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
                            ? SemanticTokens.environmentDev
                            : SemanticTokens.secondaryText
                    )
                    .frame(width: 22, height: 22)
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

    private var queriesContent: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 4) {
                if controller.sqlTabs.isEmpty {
                    VStack(spacing: 8) {
                        Text("暂无已打开的 SQL 标签")
                            .font(.caption)
                            .foregroundStyle(SemanticTokens.secondaryText)
                        Button("新建 SQL 标签 (⌘T)") { Task { await controller.openNewSqlTab() } }
                            .controlSize(.small)
                        Button("打开本地 SQL 文件 (⌘O)") { Task { await controller.openLocalSqlFile() } }
                            .controlSize(.small)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 28)
                } else {
                    ForEach(controller.sqlTabs) { sqlTab in
                        queryTabRow(sqlTab)
                    }
                }
            }
            .padding(8)
        }
    }
}

private extension WorkspaceSidebarView {
    func queryTabRow(_ sqlTab: SqlTabDocumentState) -> some View {
        let tabId = "sql:\(sqlTab.id.uuidString)"
        let isSelected = controller.tabRegistry.activeTabId == tabId
        return Button {
            controller.tabRegistry.selectTab(id: tabId)
        } label: {
            HStack(spacing: 6) {
                Image(systemName: "terminal")
                    .font(.system(size: 11))
                    .foregroundStyle(SemanticTokens.environmentTest)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: sqlTab.title)
                        .font(.system(size: 12, weight: isSelected ? .semibold : .regular))
                        .foregroundStyle(SemanticTokens.primaryText)
                        .lineLimit(1)
                    Text(verbatim: sqlTab.databaseName.isEmpty ? "默认会话" : sqlTab.databaseName)
                        .font(.system(size: 10.5, design: .monospaced))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                        .lineLimit(1)
                }
                Spacer()
                if sqlTab.transactionState.isActiveOrAborted {
                    Circle()
                        .fill(
                            sqlTab.transactionState == .inTransactionAborted
                                ? SemanticTokens.dangerAccent
                                : SemanticTokens.warningAccent
                        )
                        .frame(width: 6, height: 6)
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(
                isSelected ? SemanticTokens.textBackground : Color.clear,
                in: RoundedRectangle(cornerRadius: 6)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 6)
                    .strokeBorder(
                        isSelected ? SemanticTokens.separator.opacity(0.5) : Color.clear,
                        lineWidth: 0.5
                    )
            )
        }
        .buttonStyle(.plain)
    }

    var historyContent: some View {
        VStack(spacing: 0) {
            if controller.profile.safetyProfile != .standard {
                HStack(spacing: 6) {
                    Image(systemName: "shield.fill")
                        .font(.caption2)
                        .foregroundStyle(SemanticTokens.warningAccent)
                    Text("当前处于「\(controller.profile.safetyProfile.rawValue)」档位，历史默认不落盘。")
                        .font(.caption2)
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(SemanticTokens.controlBackground)
                Divider()
            }

            if controller.queryHistory.isEmpty {
                VStack(spacing: 6) {
                    Image(systemName: "clock")
                        .font(.title3)
                        .foregroundStyle(SemanticTokens.tertiaryText)
                    Text("暂无本地查询历史")
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 6) {
                        ForEach(controller.queryHistory) { entry in
                            historyRow(entry)
                        }
                    }
                    .padding(8)
                }
            }
        }
    }

    func historyRow(_ entry: AppQueryHistoryEntry) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(verbatim: entry.sqlText.trimmingCharacters(in: .whitespacesAndNewlines))
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
                .lineLimit(2)
            HStack(spacing: 6) {
                Circle()
                    .fill(historyStatusColor(entry.executionStatus))
                    .frame(width: 6, height: 6)
                Text(verbatim: entry.databaseName)
                    .font(.system(size: 10.5, design: .monospaced))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(1)
                Spacer()
                Text(verbatim: "\(entry.durationMs) ms")
                    .font(.system(size: 10.5).monospacedDigit())
                    .foregroundStyle(SemanticTokens.tertiaryText)
            }
        }
        .padding(8)
        .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 6))
        .overlay(
            RoundedRectangle(cornerRadius: 6)
                .strokeBorder(SemanticTokens.separator.opacity(0.5), lineWidth: 0.5)
        )
        .contentShape(Rectangle())
        .onTapGesture {
            Task {
                await controller.openNewSqlTab(
                    database: entry.databaseName.isEmpty ? nil : entry.databaseName,
                    initialSql: entry.sqlText
                )
            }
        }
        .contextMenu {
            Button("在新 SQL 标签中打开") {
                Task {
                    await controller.openNewSqlTab(
                        database: entry.databaseName.isEmpty ? nil : entry.databaseName,
                        initialSql: entry.sqlText
                    )
                }
            }
            Button("复制 SQL") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(entry.sqlText, forType: .string)
            }
        }
        .help("点击在新 SQL 标签中打开")
    }

    func historyStatusColor(_ status: String) -> Color {
        let lower = status.lowercased()
        if lower.contains("ok") || lower.contains("success") {
            return SemanticTokens.successAccent
        }
        if lower.contains("unknown") || lower.contains("disconnect") {
            return SemanticTokens.warningAccent
        }
        return SemanticTokens.dangerAccent
    }

    var sidebarFooter: some View {
        HStack(spacing: 6) {
            Menu {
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
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .frame(width: 22, height: 22)
            .help("新建查询或切换库")

            Button {
                if selectedTab == .history {
                    controller.refreshQueryHistory()
                } else {
                    Task { await controller.loadLazyRootTree() }
                }
            } label: {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: 11))
            }
            .buttonStyle(.plain)
            .foregroundStyle(SemanticTokens.secondaryText)
            .help("刷新当前侧栏")

            Spacer()

            Text(verbatim: footerCountText)
                .font(SemanticTokens.footerMetricFont)
                .foregroundStyle(SemanticTokens.tertiaryText)
        }
        .padding(.horizontal, 8)
        .frame(height: 28)
    }

    var footerCountText: String {
        switch selectedTab {
        case .objects: "\(controller.activeDatabaseObjectCount) 个对象"
        case .queries: "\(controller.sqlTabs.count) 个查询"
        case .history: "\(controller.queryHistory.count) 条记录"
        }
    }
}
