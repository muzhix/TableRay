import SwiftUI

/// Single-connection multi-tab workspace window integrating unified native toolbar,
/// tri-modal context capsule, card-style tabs, lazy object tree, paginated tables,
/// isolated SQL tabs, verification banners, and close protection.
public struct ConnectedWorkspaceView: View {
    @Bindable public var controller: ConnectedWorkspaceController
    public let onBackToConnectionCenter: () -> Void

    @State private var clearingVerificationId: String?
    @State private var clearReasonInput = ""
    @State private var isCompactWindow = false

    public init(
        controller: ConnectedWorkspaceController,
        onBackToConnectionCenter: @escaping () -> Void
    ) {
        self.controller = controller
        self.onBackToConnectionCenter = onBackToConnectionCenter
    }

    public var body: some View {
        GeometryReader { geometry in
            let compact = geometry.size.width < 1080
            VStack(spacing: 0) {
                verificationBannerIfNeeded
                HSplitView {
                    if controller.isSidebarVisible, !compact {
                        sidebarPane
                            .frame(minWidth: 200, idealWidth: SemanticTokens.defaultSidebarWidth, maxWidth: 340)
                    }
                    tabWorkspacePane
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .frame(minWidth: 1024, minHeight: 700)
            .background(SemanticTokens.windowBackground)
            .onChange(of: compact, initial: true) { _, newValue in
                isCompactWindow = newValue
            }
        }
        .toolbar {
            workspaceToolbarItems
        }
        .task {
            await controller.connectInitialSessions()
        }
        .onDisappear {
            Task { await controller.closeAllSessions() }
        }
        .sheet(isPresented: $controller.isHistoryPresented) {
            queryHistorySheet
        }
        .sheet(item: clearVerificationBinding) { item in
            clearVerificationSheet(item: item)
        }
        .alert(
            closeAlertTitle,
            isPresented: closeAlertBinding,
            actions: { closeAlertActions },
            message: { Text(closeAlertMessage) }
        )
    }

    @ToolbarContentBuilder
    private var workspaceToolbarItems: some ToolbarContent {
        ToolbarItemGroup(placement: .navigation) {
            Button {
                controller.isSidebarVisible.toggle()
            } label: {
                Image(systemName: "sidebar.left")
            }
            .help("折叠/展开侧栏 (⌘⌥S)")
            .keyboardShortcut("s", modifiers: [.command, .option])

            Button(action: onBackToConnectionCenter) {
                Image(systemName: "rectangle.stack")
            }
            .help("返回连接中心")

            WorkspaceDatabasePickerMenu(
                databases: controller.discoveredDatabases,
                activeDatabase: controller.activeDatabaseName,
                onSelectDatabase: { dbName in
                    Task { await controller.selectActiveDatabase(dbName) }
                }
            )

            Button {
                Task { await controller.openNewSqlTab() }
            } label: {
                Image(systemName: "terminal")
            }
            .help("新建独立 SQL 标签 (⌘T)")
            .keyboardShortcut("t", modifiers: .command)
        }

        ToolbarItem(placement: .principal) {
            WorkspaceContextCapsule(
                profile: controller.profile,
                capabilityMatrix: controller.capabilityMatrix,
                activeDatabase: controller.activeDatabaseName,
                activeTab: controller.activeTab,
                isCompact: isCompactWindow
            )
        }

        ToolbarItemGroup(placement: .primaryAction) {
            if let firstVerification = controller.activeConnectionVerifications.first {
                Button {
                    clearingVerificationId = firstVerification.verificationId
                    clearReasonInput = ""
                } label: {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(SemanticTokens.dangerAccent)
                }
                .help("存在 \(controller.activeConnectionVerifications.count) 项待核实记录")
            }

            Button {
                Task { await controller.refreshActiveTab() }
            } label: {
                Image(systemName: "arrow.clockwise")
            }
            .help("刷新当前视图 (⌘R)")
            .keyboardShortcut("r", modifiers: .command)

            Button {
                controller.refreshQueryHistory()
                controller.isHistoryPresented = true
            } label: {
                Image(systemName: "clock")
            }
            .help("本地查询历史")

            Button {
                controller.isQuickOpenPresented = true
            } label: {
                Image(systemName: "magnifyingglass")
            }
            .help("快速打开对象与命令 (⌘K)")
            .keyboardShortcut("k", modifiers: .command)

            Button {
                controller.isInspectorOpen.toggle()
            } label: {
                Image(systemName: "sidebar.right")
            }
            .help("显示/隐藏右侧整行检查器 (Space)")
        }
    }

    @ViewBuilder
    private var verificationBannerIfNeeded: some View {
        if let first = controller.activeConnectionVerifications.first {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(SemanticTokens.dangerAccent)
                Text("当前库存在 \(controller.activeConnectionVerifications.count) 项未决手写 SQL 待核实项（重启不自动重放）")
                    .font(.caption.weight(.semibold))
                Spacer()
                Button("核验并手动消警") {
                    clearingVerificationId = first.verificationId
                    clearReasonInput = ""
                }
                .controlSize(.small)
            }
            .padding(.horizontal, SemanticTokens.spacingMD)
            .padding(.vertical, 6)
            .background(SemanticTokens.controlBackground)
            Divider()
        }
    }

    private var sidebarPane: some View {
        VStack(spacing: 0) {
            TextField("过滤对象…", text: $controller.treeFilterText)
                .textFieldStyle(.roundedBorder)
                .controlSize(.small)
                .padding(SemanticTokens.spacingSM)
            Divider()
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

    private var tabWorkspacePane: some View {
        VStack(spacing: 0) {
            if !controller.tabRegistry.tabs.isEmpty {
                WorkspaceTabBar(
                    tabs: controller.tabRegistry.tabs,
                    activeTabId: controller.tabRegistry.activeTabId,
                    titleForTab: { controller.disambiguatedTabTitle(for: $0) },
                    onSelectTab: { controller.tabRegistry.selectTab(id: $0) },
                    onCloseTab: { tabId in
                        Task { await controller.requestCloseTab(id: tabId) }
                    },
                    onCloseOtherTabs: { keepId in
                        Task { await controller.closeOtherTabs(keeping: keepId) }
                    },
                    onNewSqlTab: {
                        Task { await controller.openNewSqlTab() }
                    }
                )
                Divider()
            }
            if let active = controller.activeTab {
                switch active {
                case .table:
                    PaginatedTableTabView(controller: controller, tabId: active.id)
                case .sql:
                    SqlTabWorkspaceView(controller: controller, tabId: active.id)
                }
            } else {
                emptyWorkspacePlaceholder
            }
        }
    }

    private var emptyWorkspacePlaceholder: some View {
        VStack(spacing: SemanticTokens.spacingMD) {
            Image(systemName: "tablecells")
                .font(.system(size: 32, weight: .light))
                .foregroundStyle(SemanticTokens.tertiaryText)
            Text("双击左侧对象打开数据表，或新建独立 SQL 标签")
                .font(.callout)
                .foregroundStyle(SemanticTokens.secondaryText)
            Button {
                Task { await controller.openNewSqlTab() }
            } label: {
                Label("新建 SQL 标签 (⌘T)", systemImage: "terminal")
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.regular)
            if let status = controller.statusMessage, !status.isEmpty {
                Text(status)
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.warningAccent)
                    .padding(.top, 4)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

private extension ConnectedWorkspaceView {
    var queryHistorySheet: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            HStack {
                Text("本地查询历史")
                    .font(.headline)
                Spacer()
                Button("关闭") { controller.isHistoryPresented = false }
            }
            if controller.profile.safetyProfile != .standard {
                Label(
                    "当前连接处于「\(controller.profile.safetyProfile.rawValue)」档位，查询历史默认不落盘。",
                    systemImage: "shield.fill"
                )
                .font(.caption)
                .foregroundStyle(SemanticTokens.warningAccent)
            }
            List(controller.queryHistory) { entry in
                VStack(alignment: .leading, spacing: 2) {
                    Text(entry.sqlText)
                        .font(.caption.monospaced())
                        .lineLimit(3)
                    let meta = "\(entry.databaseName) · \(entry.executionStatus)"
                    Text("\(meta) · \(entry.durationMs) ms · \(entry.executedAt)")
                        .font(.caption2)
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
            }
        }
        .padding(SemanticTokens.spacingMD)
        .frame(width: 560, height: 380)
    }

    var clearVerificationBinding: Binding<AppVerificationItem?> {
        Binding(
            get: {
                guard let id = clearingVerificationId else { return nil }
                return controller.activeConnectionVerifications.first { $0.verificationId == id }
            },
            set: { newItem in
                clearingVerificationId = newItem?.verificationId
            }
        )
    }

    func clearVerificationSheet(item: AppVerificationItem) -> some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            Text("待核实项人工消警")
                .font(.headline)
            Text("编号：\(item.verificationId) · 创建于 \(item.createdAt)")
                .font(.caption.monospaced())
            Text(item.expectedSummaryJson)
                .font(.caption.monospaced())
                .padding(8)
                .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 6))
            TextField("请输入核验结论原因（必填）", text: $clearReasonInput)
                .textFieldStyle(.roundedBorder)
            HStack {
                Spacer()
                Button("取消") { clearingVerificationId = nil }
                Button("确认消警") {
                    controller.clearVerificationManually(
                        verificationId: item.verificationId,
                        reason: clearReasonInput
                    )
                    clearingVerificationId = nil
                }
                .buttonStyle(.borderedProminent)
                .disabled(clearReasonInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(SemanticTokens.spacingMD)
        .frame(width: 480)
    }
}

private extension ConnectedWorkspaceView {
    var closeAlertBinding: Binding<Bool> {
        Binding(
            get: { controller.pendingCloseDecision != nil },
            set: { isPresented in
                if !isPresented {
                    controller.pendingCloseDecision = nil
                }
            }
        )
    }

    var closeAlertTitle: String {
        switch controller.pendingCloseDecision?.decision {
        case .requireTransactionRollback: "当前查询会话存在未提交事务"
        case .requireUnsavedSqlDecision: "本地 SQL 文件有未保存修改"
        default: "确认关闭"
        }
    }

    var closeAlertMessage: String {
        switch controller.pendingCloseDecision?.decision {
        case let .requireTransactionRollback(title, txState):
            "标签「\(title)」处于「\(txState.rawValue)」状态。为确保安全，TableRay 绝不在关闭时静默提交。"
        case let .requireUnsavedSqlDecision(title):
            "标签「\(title)」包含未保存到磁盘的本地 SQL 文本。"
        default:
            ""
        }
    }

    @ViewBuilder
    var closeAlertActions: some View {
        if let pending = controller.pendingCloseDecision, let tabId = pending.tabId {
            switch pending.decision {
            case .requireTransactionRollback:
                Button("回滚并关闭", role: .destructive) {
                    Task { await controller.closeSqlTabImmediately(id: tabId, rollbackFirst: true) }
                }
                Button("取消关闭", role: .cancel) {
                    controller.pendingCloseDecision = nil
                }
            case .requireUnsavedSqlDecision:
                Button("保存为文件") {
                    controller.saveSqlTabToLocalFile(tabId: tabId)
                    Task { await controller.closeSqlTabImmediately(id: tabId, rollbackFirst: false) }
                }
                Button("不保存关闭", role: .destructive) {
                    Task { await controller.closeSqlTabImmediately(id: tabId, rollbackFirst: false) }
                }
                Button("取消", role: .cancel) {
                    controller.pendingCloseDecision = nil
                }
            case .allowImmediateClose:
                EmptyView()
            }
        }
    }
}
