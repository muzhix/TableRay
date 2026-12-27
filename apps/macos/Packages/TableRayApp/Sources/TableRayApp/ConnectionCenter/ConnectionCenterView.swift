import AppKit
import SwiftUI

/// Central management view for persisted `ConnectionProfile`s, password-free import/export, and launching workspaces.
public struct ConnectionCenterView: View {
    public let engine: EngineClient
    public let keychain: any KeychainStoring
    public let onOpenWorkspace: (AppConnectionProfile, String) -> Void
    public let onEnterDemo: () -> Void

    @State private var profiles: [AppConnectionProfile] = []
    @State private var selectedProfileId: String?
    @State private var previousSelectedProfileId: String?
    @State private var detailMode: ConnectionDetailMode = .welcome
    @State private var hasLoadedInitialProfiles = false
    @State private var draft = AppProfileDraft()
    @State private var formResetToken = UUID()
    @State private var passwordInput = ""
    @State private var testResult: AppConnectionTestResult?
    @State private var isTesting = false
    @State private var feedbackMessage: String?

    public init(
        engine: EngineClient,
        keychain: any KeychainStoring,
        onOpenWorkspace: @escaping (AppConnectionProfile, String) -> Void,
        onEnterDemo: @escaping () -> Void
    ) {
        self.engine = engine
        self.keychain = keychain
        self.onOpenWorkspace = onOpenWorkspace
        self.onEnterDemo = onEnterDemo
    }

    public var body: some View {
        NavigationSplitView {
            profileSidebar
        } detail: {
            detailContent
        }
        .onAppear(perform: reloadProfiles)
    }

    @ViewBuilder
    private var detailContent: some View {
        switch detailMode {
        case .welcome:
            WelcomeView(
                onCreateConnection: beginNewDraft,
                onOpenSqlFile: {},
                onImportSanitizedProfiles: importSanitizedProfiles,
                onEnterDemoWorkspace: onEnterDemo
            )
        case .editingNew:
            ConnectionFormView(
                draft: $draft,
                passwordInput: $passwordInput,
                isCreatingNew: true,
                configRevision: nil,
                formResetToken: formResetToken,
                showCancelNew: !profiles.isEmpty,
                testResult: testResult,
                isTesting: isTesting,
                onCancelNew: cancelNewDraft,
                onReturnToWelcome: returnToWelcome,
                onTestConnection: runTestConnection,
                onSave: { _ = saveDraft() },
                onConnectNow: connectCurrentDraft
            )
        case let .editingExisting(profileId):
            let revision = profiles.first(where: { $0.connectionId == profileId })?.configRevision
            ConnectionFormView(
                draft: $draft,
                passwordInput: $passwordInput,
                isCreatingNew: false,
                configRevision: revision,
                formResetToken: formResetToken,
                showCancelNew: false,
                testResult: testResult,
                isTesting: isTesting,
                onCancelNew: {},
                onReturnToWelcome: returnToWelcome,
                onTestConnection: runTestConnection,
                onSave: { _ = saveDraft() },
                onConnectNow: connectCurrentDraft
            )
        }
    }

    private var profileSidebar: some View {
        VStack(spacing: 0) {
            List(selection: $selectedProfileId) {
                ForEach(groupedProfiles, id: \.group) { section in
                    Section(section.group) {
                        ForEach(section.items) { profile in
                            ConnectionProfileSidebarRow(profile: profile)
                                .tag(profile.connectionId)
                        }
                    }
                }
            }
            .onChange(of: selectedProfileId) { _, newId in
                handleSidebarSelectionChange(newId)
            }

            Divider()
            sidebarFooter
        }
        .frame(minWidth: 248)
    }

    private var sidebarFooter: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingXS) {
            HStack(spacing: SemanticTokens.spacingXS) {
                Button(action: beginNewDraft) {
                    Image(systemName: "plus")
                }
                .help("新建连接配置")

                Button(action: deleteSelectedProfile) {
                    Image(systemName: "minus")
                }
                .disabled(selectedProfileId == nil)
                .help("删除选中连接")

                Button(action: returnToWelcome) {
                    Image(systemName: "house")
                }
                .disabled(detailMode == .welcome)
                .help("返回欢迎页")

                Spacer()

                Button(action: importSanitizedProfiles) {
                    Image(systemName: "square.and.arrow.down")
                }
                .help("导入无密码连接清单")

                Button(action: exportSanitizedProfiles) {
                    Image(systemName: "square.and.arrow.up")
                }
                .disabled(profiles.isEmpty)
                .help("导出无密码连接清单")
            }

            if let feedbackMessage {
                Text(feedbackMessage)
                    .font(.caption2)
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(2)
            }
        }
        .padding(SemanticTokens.spacingSM)
    }

    private var groupedProfiles: [(group: String, items: [AppConnectionProfile])] {
        let grouped = Dictionary(grouping: profiles) {
            $0.groupName.isEmpty ? "默认分组" : $0.groupName
        }
        return grouped.keys.sorted().map { key in
            (group: key, items: grouped[key] ?? [])
        }
    }
}

private extension ConnectionCenterView {
    func reloadProfiles() {
        do {
            profiles = try engine.listProfiles()
            let nextMode = ConnectionFormHelper.reconcileModeOnReload(
                currentMode: detailMode,
                hasInitialized: hasLoadedInitialProfiles,
                availableProfileIds: profiles.map(\.connectionId)
            )
            hasLoadedInitialProfiles = true
            detailMode = nextMode
            if case let .editingExisting(profileId) = nextMode {
                selectedProfileId = profileId
                loadProfileIntoDraft(id: profileId)
            } else {
                selectedProfileId = nil
            }
        } catch {
            feedbackMessage = error.localizedDescription
        }
    }

    func handleSidebarSelectionChange(_ newId: String?) {
        guard let newId else {
            if case .editingExisting = detailMode {
                detailMode = .welcome
            }
            return
        }
        previousSelectedProfileId = newId
        if detailMode == .editingExisting(newId), draft.connectionId == newId {
            return
        }
        detailMode = .editingExisting(newId)
        loadProfileIntoDraft(id: newId)
    }

    func loadProfileIntoDraft(id: String) {
        testResult = nil
        guard let profile = profiles.first(where: { $0.connectionId == id }) else { return }
        draft = AppProfileDraft(
            connectionId: profile.connectionId,
            name: profile.name,
            groupName: profile.groupName,
            environmentTag: profile.environmentTag,
            safetyProfile: profile.safetyProfile,
            dialect: profile.dialect,
            host: profile.host,
            port: profile.port,
            username: profile.username,
            defaultDatabase: profile.defaultDatabase,
            timezonePolicy: profile.timezonePolicy,
            tlsPolicy: profile.tlsPolicy,
            credentialRef: profile.credentialRef
        )
        // Never touch Keychain eagerly on row selection; read lazily on Test Connection / Open Workspace.
        passwordInput = ""
        formResetToken = UUID()
    }

    func beginNewDraft() {
        if let currentId = selectedProfileId {
            previousSelectedProfileId = currentId
        }
        selectedProfileId = nil
        testResult = nil
        draft = AppProfileDraft(name: "")
        passwordInput = ""
        formResetToken = UUID()
        detailMode = .editingNew
    }

    func cancelNewDraft() {
        testResult = nil
        let nextMode = ConnectionFormHelper.modeAfterCancelingNewDraft(
            previousProfileId: previousSelectedProfileId,
            availableProfileIds: profiles.map(\.connectionId)
        )
        detailMode = nextMode
        if case let .editingExisting(profileId) = nextMode {
            selectedProfileId = profileId
            loadProfileIntoDraft(id: profileId)
        } else {
            selectedProfileId = nil
        }
    }

    func returnToWelcome() {
        testResult = nil
        selectedProfileId = nil
        detailMode = .welcome
    }

    @discardableResult
    func saveDraft() -> AppConnectionProfile? {
        do {
            var updatedDraft = draft
            updatedDraft.name = updatedDraft.name.trimmingCharacters(in: .whitespacesAndNewlines)
            updatedDraft.host = updatedDraft.host.trimmingCharacters(in: .whitespacesAndNewlines)
            updatedDraft.username = updatedDraft.username.trimmingCharacters(in: .whitespacesAndNewlines)
            let credRef = updatedDraft.credentialRef ?? "cred_\(UUID().uuidString.lowercased())"
            if !passwordInput.isEmpty {
                try keychain.saveSecret(passwordInput, forAccount: credRef)
                updatedDraft.credentialRef = credRef
            }
            let saved = try engine.saveProfile(updatedDraft)
            detailMode = .editingExisting(saved.profile.connectionId)
            selectedProfileId = saved.profile.connectionId
            previousSelectedProfileId = saved.profile.connectionId
            passwordInput = ""
            reloadProfiles()
            feedbackMessage = saved.revisionIncremented
                ? "已保存（配置修订号递增至 r\(saved.profile.configRevision)）"
                : "已保存展示字段（配置修订号保持 r\(saved.profile.configRevision)）"
            return saved.profile
        } catch {
            feedbackMessage = error.localizedDescription
            return nil
        }
    }

    func connectCurrentDraft() {
        let typedPassword = passwordInput
        guard let profile = saveDraft() else { return }
        let store = keychain
        Task {
            do {
                let secret = try await Task.detached(priority: .userInitiated) {
                    try ConnectionFormHelper.resolveActionPassword(
                        typedPassword: typedPassword,
                        credentialRef: profile.credentialRef,
                        keychain: store
                    )
                }.value
                await MainActor.run {
                    onOpenWorkspace(profile, secret)
                }
            } catch {
                await MainActor.run {
                    feedbackMessage = error.localizedDescription
                }
            }
        }
    }

    func deleteSelectedProfile() {
        guard let id = selectedProfileId,
              let target = profiles.first(where: { $0.connectionId == id })
        else { return }
        if let ref = target.credentialRef {
            try? keychain.deleteSecret(forAccount: ref)
        }
        _ = try? engine.deleteProfile(connectionId: id)
        selectedProfileId = nil
        previousSelectedProfileId = nil
        draft = AppProfileDraft()
        passwordInput = ""
        reloadProfiles()
    }

    func runTestConnection() {
        isTesting = true
        testResult = nil
        let typedPassword = passwordInput
        let currentDraft = draft
        let store = keychain
        Task {
            do {
                let secret = try await Task.detached(priority: .userInitiated) {
                    try ConnectionFormHelper.resolveActionPassword(
                        typedPassword: typedPassword,
                        credentialRef: currentDraft.credentialRef,
                        keychain: store
                    )
                }.value
                let req = ConnectionFormHelper.makeProbeRequest(draft: currentDraft, password: secret)
                let result = await engine.testConnection(req)
                await MainActor.run {
                    testResult = result
                    isTesting = false
                }
            } catch {
                await MainActor.run {
                    isTesting = false
                    feedbackMessage = error.localizedDescription
                    testResult = ConnectionFormHelper.keychainFailureTestResult(error)
                }
            }
        }
    }

    func exportSanitizedProfiles() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "tableray-connections-sanitized.json"
        if panel.runModal() == .OK, let url = panel.url {
            do {
                let json = try engine.exportProfilesSanitized()
                try json.write(to: url, atomically: true, encoding: .utf8)
                feedbackMessage = "已导出无密码连接清单（已剥离全部凭据）"
            } catch {
                feedbackMessage = error.localizedDescription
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
                hasLoadedInitialProfiles = false
                reloadProfiles()
                feedbackMessage = "已导入 \(imported.count) 个连接配置（请按需补录 Keychain 密码）"
            } catch {
                feedbackMessage = error.localizedDescription
            }
        }
    }
}
