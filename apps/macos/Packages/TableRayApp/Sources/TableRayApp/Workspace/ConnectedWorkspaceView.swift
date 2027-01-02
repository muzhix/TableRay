import SwiftUI

/// Single-connection multi-tab workspace window integrating unified native toolbar,
/// tri-modal context capsule, card-style tabs, lazy object tree, paginated tables,
/// isolated SQL tabs, verification banners, and close protection.
public struct ConnectedWorkspaceView: View {
    @Bindable public var controller: ConnectedWorkspaceController
    public let onShowConnectionCenter: () -> Void
    public let onCloseWorkspaceWindow: () -> Void

    @State private var clearingVerificationId: String?
    @State private var clearReasonInput = ""
    @State private var isCompactWindow = false
    @State private var sidebarTab: WorkspaceSidebarTab = .objects
    @State private var sidebarWidth: CGFloat = SemanticTokens.defaultSidebarWidth
    @State private var inspectorWidth: CGFloat = SemanticTokens.defaultInspectorWidth

    public init(
        controller: ConnectedWorkspaceController,
        onShowConnectionCenter: @escaping () -> Void,
        onCloseWorkspaceWindow: @escaping () -> Void = {}
    ) {
        self.controller = controller
        self.onShowConnectionCenter = onShowConnectionCenter
        self.onCloseWorkspaceWindow = onCloseWorkspaceWindow
    }

    public var body: some View {
        GeometryReader { geometry in
            let compact = geometry.size.width < 1080
            VStack(spacing: 0) {
                revisionUpdateBannerIfNeeded
                verificationBannerIfNeeded
                HStack(spacing: 0) {
                    if controller.isSidebarVisible, !compact {
                        WorkspaceSidebarView(controller: controller, selectedTab: $sidebarTab)
                            .frame(width: sidebarWidth)
                            .frame(maxHeight: .infinity)
                        WorkspaceSplitDivider(
                            width: $sidebarWidth,
                            minWidth: 196,
                            maxWidth: 360,
                            side: .leading
                        )
                    }
                    tabWorkspacePane
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    if controller.isInspectorOpen, !compact {
                        WorkspaceSplitDivider(
                            width: $inspectorWidth,
                            minWidth: 260,
                            maxWidth: 460,
                            side: .trailing
                        )
                        activeRightInspector
                            .frame(width: inspectorWidth)
                            .frame(maxHeight: .infinity)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .frame(width: geometry.size.width, height: geometry.size.height)
            .background(SemanticTokens.windowBackground)
            .onChange(of: compact, initial: true) { _, newValue in
                isCompactWindow = newValue
            }
            .background(hiddenCloseTabShortcut)
        }
        .frame(minWidth: 800, minHeight: 520)
        .toolbar {
            workspaceToolbarItems
        }
        .task {
            await controller.connectInitialSessions()
        }
        .onDisappear {
            Task { await controller.closeAllSessions() }
        }
        .sheet(isPresented: $controller.isQuickOpenPresented) {
            ConnectedQuickOpenSheet(
                controller: controller,
                onShowConnectionCenter: onShowConnectionCenter
            )
        }
        .withM3WorkspaceSheets(controller: controller)
        .sheet(item: clearVerificationBinding) { item in
            WorkspaceVerificationClearSheet(
                item: item,
                reasonInput: $clearReasonInput,
                onCancel: { clearingVerificationId = nil },
                onConfirm: {
                    controller.clearVerificationManually(
                        verificationId: item.verificationId,
                        reason: clearReasonInput
                    )
                    clearingVerificationId = nil
                }
            )
        }
        .alert(
            closeAlertTitle,
            isPresented: closeAlertBinding,
            actions: { closeAlertActions },
            message: { Text(closeAlertMessage) }
        )
        .alert(
            "当前表存在未提交的结构草稿，确定要刷新吗？",
            isPresented: schemaRefreshAlertBinding,
            actions: { schemaRefreshAlertActions },
            message: { Text(schemaRefreshAlertMessage) }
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

            Button(action: onShowConnectionCenter) {
                Image(systemName: "rectangle.stack")
            }
            .help("显示连接中心 (⌘⇧0)")

            WorkspaceDatabasePickerMenu(
                databases: controller.discoveredDatabases,
                activeDatabase: controller.activeDatabaseName,
                onSelectDatabase: { dbName in
                    Task { await controller.selectActiveDatabase(dbName) }
                },
                onExportDatabaseMultiTable: {
                    Task { await controller.openMultiTableExportSheetForActiveDatabase() }
                },
                onQuickDumpDatabaseSql: { content in
                    Task { await controller.quickDumpActiveDatabaseSql(content: content) }
                }
            )

            Button {
                Task { await controller.openNewSqlTab() }
            } label: {
                Image(systemName: "terminal")
            }
            .help("新建独立 SQL 标签 (⌘T)")
            .keyboardShortcut("t", modifiers: .command)

            Button {
                Task { await controller.openLocalSqlFile() }
            } label: {
                Image(systemName: "doc.text")
            }
            .help("打开本地 SQL 文件 (⌘O)")
            .keyboardShortcut("o", modifiers: .command)
        }

        ToolbarItem(placement: .principal) {
            HStack(spacing: 6) {
                WorkspaceContextCapsule(
                    profile: controller.profile,
                    capabilityMatrix: controller.capabilityMatrix,
                    activeDatabase: controller.activeDatabaseName,
                    activeTab: controller.activeTab,
                    isCompact: isCompactWindow,
                    onCloseWorkspaceWindow: onCloseWorkspaceWindow
                )
                if let caps = controller.capabilityMatrix, caps.isDegradedMode {
                    WorkspaceCompatibilityModeCapsule(capabilityMatrix: caps)
                }
            }
        }

        ToolbarItemGroup(placement: .primaryAction) {
            if let firstVerification = controller.activeConnectionVerifications.first {
                Button {
                    controller.activeProbeVerification = firstVerification
                    controller.activeProbeResult = nil
                    controller.activeProbeError = nil
                } label: {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(SemanticTokens.dangerAccent)
                }
                .help("存在 \(controller.activeConnectionVerifications.count) 项待核实记录，点击一键核验")
            }

            if controller.activeTab != nil {
                Button {
                    controller.openExportSheetForActiveTab()
                } label: {
                    Image(systemName: "square.and.arrow.up")
                }
                .help("导出当前数据 / SQL 脚本 (⌘⇧E)")
                .keyboardShortcut("e", modifiers: [.command, .shift])
            }

            Button {
                controller.refreshTasksAndAttention()
                controller.isTaskCenterPresented = true
            } label: {
                Image(systemName: "list.bullet.rectangle.portrait")
                    .foregroundStyle(
                        controller.attentionSummary.menuBarState == .attention
                            ? SemanticTokens.dangerAccent
                            : SemanticTokens.primaryText
                    )
            }
            .help("打开统一任务中心与待核实项 (⌘⇧J)")
            .keyboardShortcut("j", modifiers: [.command, .shift])

            Button {
                Task { await controller.refreshActiveTab() }
            } label: {
                Image(systemName: "arrow.clockwise")
            }
            .help("刷新当前视图 (⌘R)")
            .keyboardShortcut("r", modifiers: .command)

            Button {
                controller.isSidebarVisible = true
                sidebarTab = .history
                controller.refreshQueryHistory()
            } label: {
                Image(systemName: "clock")
            }
            .help("查看本地查询历史")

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
                    .foregroundStyle(
                        controller.isInspectorOpen ? SemanticTokens.interactiveAccent : SemanticTokens.primaryText
                    )
            }
            .help("显示/隐藏右侧整行检查器（查看选中行完整字段与 JSON，Space）")
        }
    }
}

private extension ConnectedWorkspaceView {
    @ViewBuilder
    var revisionUpdateBannerIfNeeded: some View {
        if let banner = controller.pendingRevisionUpdateBanner {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "info.circle.fill")
                    .foregroundStyle(SemanticTokens.warningAccent)
                Text(banner)
                    .font(.caption.weight(.medium))
                Spacer()
                Button("忽略") {
                    controller.pendingRevisionUpdateBanner = nil
                }
                .controlSize(.small)
            }
            .padding(.horizontal, SemanticTokens.spacingMD)
            .padding(.vertical, 6)
            .background(SemanticTokens.bannerWarningSurface)
            Rectangle()
                .fill(SemanticTokens.bannerWarningBorder)
                .frame(height: 0.75)
        }
    }

    @ViewBuilder
    var verificationBannerIfNeeded: some View {
        if let first = controller.activeConnectionVerifications.first {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(SemanticTokens.dangerAccent)
                Text("当前库存在 \(controller.activeConnectionVerifications.count) 项未决手写 SQL 待核实项（重启不自动重放）")
                    .font(.caption.weight(.semibold))
                Spacer()
                Button("一键核验 / 消警") {
                    controller.activeProbeVerification = first
                    controller.activeProbeResult = nil
                    controller.activeProbeError = nil
                }
                .controlSize(.small)
            }
            .padding(.horizontal, SemanticTokens.spacingMD)
            .padding(.vertical, 6)
            .background(SemanticTokens.bannerDangerSurface)
            Rectangle()
                .fill(SemanticTokens.bannerDangerBorder)
                .frame(height: 0.75)
        }
    }

    var tabWorkspacePane: some View {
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

    var emptyWorkspacePlaceholder: some View {
        VStack(spacing: SemanticTokens.spacingMD) {
            Image(systemName: "tablecells")
                .font(.system(size: 32, weight: .light))
                .foregroundStyle(SemanticTokens.tertiaryText)
            Text("双击左侧对象打开数据表，或新建独立 SQL 标签")
                .font(.callout)
                .foregroundStyle(SemanticTokens.secondaryText)
            HStack(spacing: SemanticTokens.spacingSM) {
                Button {
                    Task { await controller.openNewSqlTab() }
                } label: {
                    Label("新建 SQL 标签 (⌘T)", systemImage: "terminal")
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.regular)

                Button {
                    Task { await controller.openLocalSqlFile() }
                } label: {
                    Label("打开本地 SQL 文件 (⌘O)", systemImage: "doc.text")
                }
                .controlSize(.regular)
            }
            if let status = controller.statusMessage, !status.isEmpty {
                Text(status)
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.warningAccent)
                    .padding(.top, 4)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    var hiddenCloseTabShortcut: some View {
        Button("") {
            if let activeId = controller.tabRegistry.activeTabId {
                Task { await controller.requestCloseTab(id: activeId) }
            } else {
                onCloseWorkspaceWindow()
            }
        }
        .keyboardShortcut("w", modifiers: .command)
        .frame(width: 0, height: 0)
        .opacity(0)
        .accessibilityHidden(true)
    }

    var clearVerificationBinding: Binding<AppVerificationItem?> {
        Binding(
            get: {
                guard let id = clearingVerificationId else { return nil }
                return controller.activeConnectionVerifications.first { $0.verificationId == id }
            },
            set: { clearingVerificationId = $0?.verificationId }
        )
    }
}
