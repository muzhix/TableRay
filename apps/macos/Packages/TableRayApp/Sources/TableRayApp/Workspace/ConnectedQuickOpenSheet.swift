import SwiftUI

/// Entry item displayed in the connected workspace `⌘K` Quick Open sheet (`DESIGN.md §6.1`).
enum ConnectedQuickOpenItem: Identifiable, Equatable {
    case object(AppObjectSummary)
    case openSqlTab(tabId: String, title: String, database: String)
    case command(id: String, title: String, subtitle: String, symbol: String)

    var id: String {
        switch self {
        case let .object(obj): "obj:\(obj.id)"
        case let .openSqlTab(tabId, _, _): "tab:\(tabId)"
        case let .command(id, _, _, _): "cmd:\(id)"
        }
    }

    var title: String {
        switch self {
        case let .object(obj): obj.identity.objectName
        case let .openSqlTab(_, title, _): title
        case let .command(_, title, _, _): title
        }
    }

    var subtitle: String {
        switch self {
        case let .object(obj):
            if let schema = obj.identity.schema, !schema.isEmpty {
                return "\(obj.identity.database) · \(schema)"
            }
            return obj.identity.database
        case let .openSqlTab(_, _, database):
            return database.isEmpty ? "已打开 SQL 标签" : "SQL 标签 · \(database)"
        case let .command(_, _, subtitle, _):
            return subtitle
        }
    }

    var symbolName: String {
        switch self {
        case let .object(obj): obj.identity.objectType == .view ? "eye" : "tablecells"
        case .openSqlTab: "terminal"
        case let .command(_, _, _, symbol): symbol
        }
    }

    var isMonospacedTitle: Bool {
        if case .object = self { return true }
        return false
    }
}

/// IME-safe `⌘K` Quick Open panel for `ConnectedWorkspaceView` covering loaded objects, open SQL tabs, and commands.
public struct ConnectedQuickOpenSheet: View {
    @Bindable public var controller: ConnectedWorkspaceController
    public let onShowConnectionCenter: () -> Void

    @State private var query = ""
    @State private var selectedId: String?

    public init(
        controller: ConnectedWorkspaceController,
        onShowConnectionCenter: @escaping () -> Void
    ) {
        self.controller = controller
        self.onShowConnectionCenter = onShowConnectionCenter
    }

    private var filteredItems: [ConnectedQuickOpenItem] {
        var items: [ConnectedQuickOpenItem] = []
        items.append(contentsOf: controller.loadedObjectsCatalog.map { .object($0) })
        items.append(
            contentsOf: controller.sqlTabs.map { tab in
                .openSqlTab(tabId: "sql:\(tab.id.uuidString)", title: tab.title, database: tab.databaseName)
            }
        )
        let hasActiveDb = !(controller.activeDatabaseName ?? controller.profile.defaultDatabase ?? "").isEmpty
        let dbExportDesc = CommandRegistry.resolve(
            .exportDatabaseSql,
            context: CommandFocusContext(hasActiveDatabase: hasActiveDb)
        )
        items.append(contentsOf: [
            .command(
                id: "schema-compare",
                title: CommandRegistry.resolve(.schemaCompare, context: CommandFocusContext()).title,
                subtitle: "快捷键 ⌘⇧D · 打开独立跨环境结构比较窗口（仅生成导出 SQL）",
                symbol: "arrow.left.arrow.right.square"
            ),
            .command(
                id: "export-data",
                title: CommandRegistry.resolve(.exportData, context: CommandFocusContext(hasActiveObject: true)).title,
                subtitle: "快捷键 ⌘⇧E · 流式原子导出 CSV / JSON / SQL 脚本",
                symbol: "square.and.arrow.up"
            ),
            .command(
                id: "export-database-sql",
                title: dbExportDesc.title,
                subtitle: activeDbExportSubtitle(action: "自定义勾选多表，导出仅结构 / 仅数据 / 结构与数据 .sql"),
                symbol: "square.and.arrow.up.on.square"
            ),
            .command(
                id: "dump-database-structure-and-data",
                title: "转储当前库 SQL（结构与数据）…",
                subtitle: activeDbExportSubtitle(action: "快捷导出整库全部表 DDL + 数据，只读一致性快照不锁表"),
                symbol: "externaldrive.badge.checkmark"
            ),
            .command(
                id: "dump-database-structure-only",
                title: "转储当前库 SQL（仅结构）…",
                subtitle: activeDbExportSubtitle(action: "快捷导出整库全部表建表 DDL、索引与约束"),
                symbol: "doc.badge.gearshape"
            ),
            .command(
                id: "task-center",
                title: CommandRegistry.resolve(.openTaskCenter, context: CommandFocusContext()).title,
                subtitle: "快捷键 ⌘⇧J · 查看导出进度、执行回执与待核实项",
                symbol: "list.bullet.rectangle.portrait"
            ),
            .command(
                id: "create-table",
                title: "新建表…",
                subtitle: "在当前库/Schema 创建简单表",
                symbol: "tablecells.badge.ellipsis"
            ),
            .command(id: "new-sql", title: "新建独立 SQL 标签", subtitle: "快捷键 ⌘T", symbol: "terminal"),
            .command(id: "open-sql-file", title: "打开本地 SQL 文件…", subtitle: "快捷键 ⌘O", symbol: "doc.text"),
            .command(id: "refresh", title: "刷新当前视图与对象树", subtitle: "快捷键 ⌘R", symbol: "arrow.clockwise"),
            .command(id: "inspector", title: "显示/隐藏右侧整行检查器", subtitle: "快捷键 Space", symbol: "sidebar.right"),
            .command(
                id: "conn-center",
                title: "显示连接中心",
                subtitle: "快捷键 ⌘⇧0 · 打开或切换其他连接工作窗口",
                symbol: "rectangle.stack"
            ),
            .command(
                id: "open-settings",
                title: "打开设置…",
                subtitle: "快捷键 ⌘, · 外观、菜单栏与网格偏好",
                symbol: "gearshape"
            ),
            .command(
                id: "appearance-system",
                title: "外观：跟随系统",
                subtitle: "自动适配 macOS 浅色与深色外观",
                symbol: "circle.lefthalf.filled"
            ),
            .command(
                id: "appearance-light",
                title: "外观：切换为浅色",
                subtitle: "应用内窗口即时切换为浅色风格",
                symbol: "sun.max"
            ),
            .command(
                id: "appearance-dark",
                title: "外观：切换为深色",
                subtitle: "应用内窗口即时切换为深色风格",
                symbol: "moon"
            ),
        ])
        if case let .table(tableTab) = controller.activeTab {
            items.append(
                .command(
                    id: "import-csv",
                    title: "导入 CSV 到「\(tableTab.target.objectName)」…",
                    subtitle: "客户端全文件预检 · 分批遇错即停",
                    symbol: "square.and.arrow.down"
                )
            )
        }

        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !trimmed.isEmpty else { return items }
        return items.filter { item in
            item.title.lowercased().contains(trimmed) || item.subtitle.lowercased().contains(trimmed)
        }
    }

    public var body: some View {
        let items = filteredItems
        VStack(spacing: 0) {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "magnifyingglass")
                    .foregroundStyle(SemanticTokens.secondaryText)
                IMESafeSearchField(
                    text: $query,
                    placeholder: "搜索表、视图、已开标签或命令…",
                    onCommit: { activateSelected(in: items) },
                    onMoveUp: { moveSelection(delta: -1, in: items) },
                    onMoveDown: { moveSelection(delta: 1, in: items) },
                    onEscape: { controller.isQuickOpenPresented = false }
                )
            }
            .padding(SemanticTokens.spacingMD)

            Divider()

            List(items, selection: $selectedId) { item in
                HStack(spacing: SemanticTokens.spacingSM) {
                    Image(systemName: item.symbolName)
                        .font(.system(size: 12))
                        .foregroundStyle(SemanticTokens.interactiveAccent)
                        .frame(width: 18)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: item.title)
                            .font(
                                item.isMonospacedTitle
                                    ? .system(size: 12.5, weight: .medium, design: .monospaced)
                                    : .system(size: 12.5, weight: .medium)
                            )
                        Text(verbatim: item.subtitle)
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(SemanticTokens.secondaryText)
                    }
                    Spacer()
                    EnvironmentBadge(
                        tag: controller.profile.environmentTag,
                        safetyProfile: controller.profile.safetyProfile,
                        isDemoData: false
                    )
                }
                .contentShape(Rectangle())
                .onTapGesture {
                    activate(item)
                }
            }
            .frame(minHeight: 260, maxHeight: 360)
        }
        .frame(width: 560)
        .onChange(of: query, initial: true) { _, _ in
            let current = filteredItems
            if let existing = selectedId, current.contains(where: { $0.id == existing }) {
                return
            }
            selectedId = current.first?.id
        }
    }
}

private extension ConnectedQuickOpenSheet {
    func moveSelection(delta: Int, in items: [ConnectedQuickOpenItem]) {
        guard !items.isEmpty else { return }
        if let currentId = selectedId, let idx = items.firstIndex(where: { $0.id == currentId }) {
            let nextIdx = max(0, min(items.count - 1, idx + delta))
            selectedId = items[nextIdx].id
        } else {
            selectedId = items.first?.id
        }
    }

    func activateSelected(in items: [ConnectedQuickOpenItem]) {
        guard let target = items.first(where: { $0.id == selectedId }) ?? items.first else { return }
        activate(target)
    }

    func activate(_ item: ConnectedQuickOpenItem) {
        controller.isQuickOpenPresented = false
        switch item {
        case let .object(summary):
            Task { await controller.openTable(summary) }
        case let .openSqlTab(tabId, _, _):
            controller.tabRegistry.selectTab(id: tabId)
        case let .command(id, _, _, _):
            activateCommand(id: id)
        }
    }

    func activateCommand(id: String) {
        if activateAppearanceCommand(id: id) || activateTransferCommand(id: id) {
            return
        }
        switch id {
        case "schema-compare": launchSchemaCompare()
        case "create-table": controller.openCreateTableSheet()
        case "new-sql": Task { await controller.openNewSqlTab() }
        case "open-sql-file": Task { await controller.openLocalSqlFile() }
        case "refresh": Task { await controller.refreshActiveTab() }
        case "inspector": controller.isInspectorOpen.toggle()
        case "conn-center": onShowConnectionCenter()
        default: break
        }
    }

    func activateTransferCommand(id: String) -> Bool {
        switch id {
        case "export-data":
            controller.openExportSheetForActiveTab()
        case "export-database-sql":
            Task { await controller.openMultiTableExportSheetForActiveDatabase() }
        case "dump-database-structure-and-data":
            Task { await controller.quickDumpActiveDatabaseSql(content: .structureAndData) }
        case "dump-database-structure-only":
            Task { await controller.quickDumpActiveDatabaseSql(content: .structureOnly) }
        case "task-center":
            controller.refreshTasksAndAttention()
            controller.isTaskCenterPresented = true
        case "import-csv":
            launchImportCsvForActiveTable()
        default:
            return false
        }
        return true
    }

    func activeDbExportSubtitle(action: String) -> String {
        if let database = controller.activeDatabaseName ?? controller.profile.defaultDatabase, !database.isEmpty {
            return "当前库：\(database) · \(action)"
        }
        return action
    }

    func launchSchemaCompare() {
        let activeTarget: AppObjectIdentity? = if case let .table(tableTab) = controller.activeTab {
            tableTab.target
        } else {
            nil
        }
        AppRuntime.shared.openSchemaCompare(
            sourceConnectionId: controller.profile.connectionId,
            database: activeTarget?.database ?? controller.activeDatabaseName,
            schema: activeTarget?.schema,
            tableName: activeTarget?.objectName
        )
    }

    func launchImportCsvForActiveTable() {
        if case let .table(tableTab) = controller.activeTab {
            Task { await controller.openImportWizardSheet(for: tableTab.target) }
        }
    }

    func activateAppearanceCommand(id: String) -> Bool {
        switch id {
        case "open-settings":
            AppRuntime.shared.openSettingsWindow()
        case "appearance-system":
            AppRuntime.shared.preferences.appearanceMode = .system
        case "appearance-light":
            AppRuntime.shared.preferences.appearanceMode = .light
        case "appearance-dark":
            AppRuntime.shared.preferences.appearanceMode = .dark
        default:
            return false
        }
        return true
    }
}
