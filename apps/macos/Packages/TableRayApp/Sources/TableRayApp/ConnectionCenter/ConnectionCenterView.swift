import AppKit
import SwiftUI

/// Singleton connection launcher hub:
/// - 0 saved profiles -> centered `WelcomeView` (`DESIGN.md §5.1`).
/// - >=1 saved profiles -> high-frequency connection launcher with unified sidebar, reliable single-click selection,
///   double-click/Return launch, connectivity probe dots, modal sheet editing (`⌘E`), and guarded deletion (`⌘⌫`).
public struct ConnectionCenterView: View {
    public let engine: EngineClient
    public let keychain: any KeychainStoring
    @Bindable public var runtime: AppRuntime
    public let onOpenWorkspace: (AppConnectionProfile, String, String?, Bool) -> Void

    @State var profiles: [AppConnectionProfile] = []
    @State var selectedScope: ConnectionHubFilter = .all
    @State var selectedProfileId: String?
    @State var searchText = ""
    @State var editorSheet: ConnectionEditorSheet?
    @State var draft = AppProfileDraft()
    @State var formResetToken = UUID()
    @State var passwordInput = ""
    @State var sshPasswordInput = ""
    @State var testResult: AppConnectionTestResult?
    @State var isTesting = false
    @State var probeStatuses: [String: ConnectionProbeStatus] = [:]
    @State var feedback: ConnectionFeedbackBanner?
    @State var pendingDeleteProfile: AppConnectionProfile?
    @State var blockedDeleteProfile: (profile: AppConnectionProfile, count: Int)?
    @State var lastTapProfileId: String?
    @State var lastTapDate: Date = .distantPast

    public init(
        engine: EngineClient,
        keychain: any KeychainStoring,
        runtime: AppRuntime,
        onOpenWorkspace: @escaping (AppConnectionProfile, String, String?, Bool) -> Void
    ) {
        self.engine = engine
        self.keychain = keychain
        self.runtime = runtime
        self.onOpenWorkspace = onOpenWorkspace
    }

    public var body: some View {
        Group {
            if profiles.isEmpty {
                WelcomeView(
                    onCreateConnection: beginNewDraft,
                    onImportSanitizedProfiles: importSanitizedProfiles,
                    onOpenSettings: { runtime.openSettingsWindow() }
                )
            } else {
                launcherSplitView
                    .searchable(
                        text: $searchText,
                        placement: .toolbar,
                        prompt: "搜索连接、主机或环境…"
                    )
            }
        }
        .frame(minWidth: 720, minHeight: 460)
        .toolbar {
            if !profiles.isEmpty {
                launcherToolbarItems
            }
        }
        .onAppear(perform: reloadProfiles)
        .sheet(item: $editorSheet) { sheet in
            editorSheetContent(for: sheet)
        }
        .alert(deleteConfirmTitle, isPresented: deleteConfirmBinding, presenting: pendingDeleteProfile) { target in
            Button("取消", role: .cancel) { pendingDeleteProfile = nil }
            Button("删除连接", role: .destructive) {
                performConfirmedDelete(target)
                pendingDeleteProfile = nil
            }
        } message: { target in
            Text(deleteConfirmMessage(for: target))
        }
        .alert("无法删除使用中的连接配置", isPresented: blockedDeleteBinding, presenting: blockedDeleteProfile) { blocked in
            Button("取消", role: .cancel) { blockedDeleteProfile = nil }
            Button("前往该工作窗口") {
                _ = runtime.focusFirstWorkspace(forConnectionId: blocked.profile.connectionId)
                blockedDeleteProfile = nil
            }
        } message: { blocked in
            Text(
                "连接配置「\(blocked.profile.name)」当前正在 \(blocked.count) 个工作窗口中使用。"
                    + "删除配置前请先关闭对应工作窗口，以确保未提交草稿与活动事务受到关闭保护。"
            )
        }
    }

    private func editorSheetContent(for sheet: ConnectionEditorSheet) -> some View {
        let isNew = switch sheet {
        case .create, .duplicate: true
        case .edit: false
        }
        let revision: UInt64? = if case let .edit(profileId) = sheet {
            profiles.first { $0.connectionId == profileId }?.configRevision
        } else {
            nil
        }
        return ConnectionFormView(
            draft: $draft,
            passwordInput: $passwordInput,
            sshPasswordInput: $sshPasswordInput,
            isCreatingNew: isNew,
            configRevision: revision,
            formResetToken: formResetToken,
            testResult: testResult,
            isTesting: isTesting,
            onCancel: { editorSheet = nil },
            onRequestDelete: isNew ? nil : {
                if case let .edit(profileId) = sheet {
                    let target = profiles.first { $0.connectionId == profileId }
                    if let target {
                        editorSheet = nil
                        requestDelete(target)
                    }
                }
            },
            onTestConnection: runFormTestConnection,
            onSave: {
                if saveDraft() != nil { editorSheet = nil }
            },
            onConnectNow: saveAndConnectFromSheet
        )
        .frame(width: 640, height: 600)
    }
}

private extension ConnectionCenterView {
    @ToolbarContentBuilder
    var launcherToolbarItems: some ToolbarContent {
        ToolbarItem(placement: .primaryAction) {
            Button(action: beginNewDraft) {
                Label("新建连接", systemImage: "plus")
            }
            .keyboardShortcut("n", modifiers: .command)
            .help("新建连接配置 (⌘N)")
        }
    }

    var launcherSplitView: some View {
        HStack(spacing: 0) {
            ConnectionCenterSidebarView(
                profiles: profiles,
                recentProfileCount: recentProfileCount,
                groupNames: allGroupNames,
                selectedScope: $selectedScope,
                onOpenSettings: { runtime.openSettingsWindow() },
                onImportProfiles: importSanitizedProfiles,
                onExportProfiles: exportSanitizedProfiles
            )
            .frame(width: 204)

            Divider()

            VStack(spacing: 0) {
                profileListPane
                Divider()
                ConnectionCenterFooterBar(
                    selectedProfile: selectedProfile,
                    isSelectedOpen: selectedProfile.map {
                        runtime.activeConnectionIds.contains($0.connectionId)
                    } ?? false,
                    isTesting: isTesting && editorSheet == nil,
                    feedback: feedback,
                    onTest: {
                        if let selected = selectedProfile { runQuickTestConnection(for: selected) }
                    },
                    onEdit: {
                        if let selected = selectedProfile { beginEdit(selected) }
                    },
                    onDisconnect: {
                        if let selected = selectedProfile { disconnectProfile(selected) }
                    },
                    onOpenWorkspace: {
                        if let selected = selectedProfile { openProfile(selected, forceNewWindow: false) }
                    }
                )
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(SemanticTokens.windowBackground)
        .background(hiddenLauncherShortcuts)
    }

    @ViewBuilder
    var profileListPane: some View {
        let items = filteredProfiles
        if items.isEmpty {
            VStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 28, weight: .light))
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Text(searchText.isEmpty ? "当前分组暂无连接配置" : "未找到匹配的连接配置")
                    .font(.callout)
                    .foregroundStyle(SemanticTokens.secondaryText)
                if !searchText.isEmpty {
                    Button("清空搜索") { searchText = "" }
                        .controlSize(.small)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(SemanticTokens.windowBackground)
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 14) {
                    if selectedScope == .all, searchText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        ForEach(groupedFilteredProfiles(items), id: \.group) { section in
                            groupCardSection(title: section.group, items: section.items)
                        }
                    } else {
                        groupCardSection(title: currentScopeHeading, items: items)
                    }
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 14)
            }
            .background(SemanticTokens.windowBackground)
        }
    }

    func groupCardSection(title: String, items: [AppConnectionProfile]) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Text(verbatim: title)
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(SemanticTokens.secondaryText)
                Text(verbatim: "\(items.count)")
                    .font(.system(size: 10.5).monospacedDigit())
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Spacer()
            }
            .padding(.horizontal, 4)

            ForEach(items) { profile in
                launcherRow(for: profile)
            }
        }
    }

    func launcherRow(for profile: AppConnectionProfile) -> some View {
        let isOpen = runtime.activeConnectionIds.contains(profile.connectionId)
        let isSelected = selectedProfileId == profile.connectionId
        return ConnectionLauncherRow(
            profile: profile,
            isSelected: isSelected,
            isOpenInWorkspace: isOpen,
            probeStatus: probeStatuses[profile.connectionId],
            onTapCard: { handleCardTap(profile) },
            onOpenWorkspace: {
                selectedProfileId = profile.connectionId
                openProfile(profile, forceNewWindow: false)
            },
            onDisconnect: {
                selectedProfileId = profile.connectionId
                disconnectProfile(profile)
            },
            onEdit: {
                selectedProfileId = profile.connectionId
                beginEdit(profile)
            }
        )
        .contextMenu {
            profileContextMenu(for: profile, isOpen: isOpen)
        }
    }

    @ViewBuilder
    func profileContextMenu(for profile: AppConnectionProfile, isOpen: Bool) -> some View {
        Button {
            selectedProfileId = profile.connectionId
            openProfile(profile, forceNewWindow: false)
        } label: {
            Label(isOpen ? "切换到工作窗口" : "打开工作窗口", systemImage: "arrow.up.right.square")
        }
        if isOpen {
            let openCount = runtime.openWorkspaceCount(forConnectionId: profile.connectionId)
            Button {
                selectedProfileId = profile.connectionId
                disconnectProfile(profile)
            } label: {
                Label(
                    openCount > 1 ? "断开并关闭全部工作窗口（\(openCount)）" : "断开并关闭工作窗口",
                    systemImage: "xmark.circle"
                )
            }
        }
        Button {
            selectedProfileId = profile.connectionId
            openProfile(profile, forceNewWindow: true)
        } label: {
            Label("在新窗口中打开", systemImage: "plus.rectangle.on.rectangle")
        }
        Divider()
        Button {
            selectedProfileId = profile.connectionId
            beginEdit(profile)
        } label: {
            Label("编辑配置…", systemImage: "pencil")
        }
        Button {
            selectedProfileId = profile.connectionId
            runQuickTestConnection(for: profile)
        } label: {
            Label("测试连接", systemImage: "antenna.radiowaves.left.and.right")
        }
        Button { beginDuplicate(profile) } label: { Label("复制配置", systemImage: "doc.on.doc") }
        Button {
            exportSanitizedProfiles(selectedIds: [profile.connectionId])
        } label: {
            Label("导出此配置（无密码）", systemImage: "square.and.arrow.up")
        }
        Divider()
        Button(role: .destructive) {
            requestDelete(profile)
        } label: {
            Label("删除连接…", systemImage: "trash")
        }
    }

    var hiddenLauncherShortcuts: some View {
        Group {
            Button("") {
                if let selected = selectedProfile, editorSheet == nil {
                    openProfile(selected, forceNewWindow: false)
                }
            }
            .keyboardShortcut(.return, modifiers: [])

            Button("") {
                if let selected = selectedProfile, editorSheet == nil { beginEdit(selected) }
            }
            .keyboardShortcut("e", modifiers: .command)

            Button("") {
                if let selected = selectedProfile, editorSheet == nil { requestDelete(selected) }
            }
            .keyboardShortcut(.delete, modifiers: .command)

            Button("") {
                if editorSheet == nil { moveSelection(delta: -1) }
            }
            .keyboardShortcut(.upArrow, modifiers: [])

            Button("") {
                if editorSheet == nil { moveSelection(delta: 1) }
            }
            .keyboardShortcut(.downArrow, modifiers: [])
        }
        .frame(width: 0, height: 0)
        .opacity(0)
        .accessibilityHidden(true)
    }
}

extension ConnectionCenterView {
    func exportSanitizedProfiles() {
        exportSanitizedProfiles(selectedIds: [])
    }

    func exportSanitizedProfiles(selectedIds: [String]) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "tableray-connections-sanitized.json"
        if panel.runModal() == .OK, let url = panel.url {
            do {
                let json = try engine.exportProfilesSanitized(selectedIds: selectedIds)
                try json.write(to: url, atomically: true, encoding: .utf8)
                setFeedback("已导出无密码连接清单（已剥离全部凭据）", tone: .success)
            } catch {
                setFeedback(error.localizedDescription, tone: .error)
            }
        }
    }

    func importSanitizedProfiles() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        if panel.runModal() == .OK, let url = panel.url {
            do {
                let json = try String(contentsOf: url, encoding: .utf8)
                let imported = try engine.importProfilesSanitized(jsonPayload: json)
                reloadProfiles()
                setFeedback("已导入 \(imported.count) 个连接配置（请按需编辑补录 Keychain 密码）", tone: .success)
            } catch {
                setFeedback(error.localizedDescription, tone: .error)
            }
        }
    }
}
