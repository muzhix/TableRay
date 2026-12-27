import SwiftUI

/// Single-connection multi-tab workspace window integrating unified native toolbar,
/// tri-modal context capsule, card-style tabs, lazy object tree, paginated tables,
/// isolated SQL tabs, verification banners, and close protection.
public struct ConnectedWorkspaceView: View {
    @Bindable public var controller: ConnectedWorkspaceController
    public let onShowConnectionCenter: () -> Void

    @State private var clearingVerificationId: String?
    @State private var clearReasonInput = ""
    @State private var isCompactWindow = false
    @State private var sidebarTab: WorkspaceSidebarTab = .objects
    @State private var sidebarWidth: CGFloat = SemanticTokens.defaultSidebarWidth
    @State private var inspectorWidth: CGFloat = SemanticTokens.defaultInspectorWidth

    public init(
        controller: ConnectedWorkspaceController,
        onShowConnectionCenter: @escaping () -> Void
    ) {
        self.controller = controller
        self.onShowConnectionCenter = onShowConnectionCenter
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
                        ConnectedRowInspectorView(controller: controller)
                            .frame(width: inspectorWidth)
                            .frame(maxHeight: .infinity)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .frame(minWidth: 1024, minHeight: 700)
            .background(SemanticTokens.windowBackground)
            .onChange(of: compact, initial: true) { _, newValue in
                isCompactWindow = newValue
            }
            .background(hiddenCloseTabShortcut)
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
        .sheet(isPresented: $controller.isQuickOpenPresented) {
            ConnectedQuickOpenSheet(
                controller: controller,
                onShowConnectionCenter: onShowConnectionCenter
            )
        }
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
                        controller.isInspectorOpen ? SemanticTokens.environmentDev : SemanticTokens.primaryText
                    )
            }
            .help("显示/隐藏右侧整行检查器（查看选中行完整字段与 JSON，Space）")
        }
    }

    @ViewBuilder
    private var revisionUpdateBannerIfNeeded: some View {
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
            .background(SemanticTokens.controlBackground)
            Divider()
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
}

private extension ConnectedWorkspaceView {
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
