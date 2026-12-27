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
    @State private var draft = AppProfileDraft()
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
            if profiles.isEmpty, draft.connectionId == nil, draft.name.isEmpty {
                WelcomeView(
                    onCreateConnection: beginNewDraft,
                    onOpenSqlFile: {},
                    onImportSanitizedProfiles: importSanitizedProfiles,
                    onEnterDemoWorkspace: onEnterDemo
                )
            } else {
                ConnectionFormView(
                    draft: $draft,
                    passwordInput: $passwordInput,
                    testResult: testResult,
                    isTesting: isTesting,
                    onTestConnection: runTestConnection,
                    onSave: { _ = saveDraft() },
                    onConnectNow: connectCurrentDraft
                )
            }
        }
        .onAppear(perform: reloadProfiles)
    }

    private var profileSidebar: some View {
        VStack(spacing: 0) {
            List(selection: $selectedProfileId) {
                ForEach(groupedProfiles, id: \.group) { section in
                    Section(section.group) {
                        ForEach(section.items) { profile in
                            profileRow(profile)
                                .tag(profile.connectionId)
                        }
                    }
                }
            }
            .onChange(of: selectedProfileId) { _, newId in
                selectProfile(id: newId)
            }

            Divider()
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
            .padding(SemanticTokens.spacingSM)

            if let feedbackMessage {
                Text(feedbackMessage)
                    .font(.caption2)
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .padding(.horizontal, SemanticTokens.spacingSM)
                    .padding(.bottom, SemanticTokens.spacingXS)
            }
        }
        .frame(minWidth: 240)
    }

    private func profileRow(_ profile: AppConnectionProfile) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: SemanticTokens.spacingXS) {
                Image(systemName: profile.environmentTag.symbolName)
                    .font(.caption2)
                Text(profile.name)
                    .font(.subheadline.weight(.medium))
                Spacer()
                Text("r\(profile.configRevision)")
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(SemanticTokens.tertiaryText)
            }
            HStack(spacing: SemanticTokens.spacingXS) {
                Text("\(profile.dialect.rawValue) · \(profile.host):\(profile.port)")
                    .font(.caption2)
                    .foregroundStyle(SemanticTokens.secondaryText)
                if let warn = profile.tlsWarningLabel {
                    Text(warn)
                        .font(.caption2)
                        .foregroundStyle(SemanticTokens.warningAccent)
                }
            }
        }
        .padding(.vertical, 2)
    }

    private var groupedProfiles: [(group: String, items: [AppConnectionProfile])] {
        let grouped = Dictionary(grouping: profiles) {
            $0.groupName.isEmpty ? "默认分组" : $0.groupName
        }
        return grouped.keys.sorted().map { key in
            (group: key, items: grouped[key] ?? [])
        }
    }

    private func reloadProfiles() {
        do {
            profiles = try engine.listProfiles()
            if selectedProfileId == nil, let first = profiles.first {
                selectedProfileId = first.connectionId
                selectProfile(id: first.connectionId)
            }
        } catch {
            feedbackMessage = error.localizedDescription
        }
    }

    private func selectProfile(id: String?) {
        testResult = nil
        guard let id, let profile = profiles.first(where: { $0.connectionId == id }) else { return }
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
        if let ref = profile.credentialRef {
            passwordInput = (try? keychain.loadSecret(forAccount: ref)) ?? ""
        } else {
            passwordInput = ""
        }
    }

    private func beginNewDraft() {
        selectedProfileId = nil
        testResult = nil
        draft = AppProfileDraft(name: "新连接")
        passwordInput = ""
    }

    @discardableResult
    private func saveDraft() -> AppConnectionProfile? {
        do {
            var updatedDraft = draft
            let credRef = updatedDraft.credentialRef ?? "cred_\(UUID().uuidString.lowercased())"
            if !passwordInput.isEmpty {
                try keychain.saveSecret(passwordInput, forAccount: credRef)
                updatedDraft.credentialRef = credRef
            }
            let saved = try engine.saveProfile(updatedDraft)
            reloadProfiles()
            selectedProfileId = saved.profile.connectionId
            feedbackMessage = saved.revisionIncremented
                ? "已保存（配置修订号递增至 r\(saved.profile.configRevision)）"
                : "已保存展示字段（配置修订号保持 r\(saved.profile.configRevision)）"
            return saved.profile
        } catch {
            feedbackMessage = error.localizedDescription
            return nil
        }
    }

    private func connectCurrentDraft() {
        guard let profile = saveDraft() else { return }
        let secret = if !passwordInput.isEmpty {
            passwordInput
        } else if let ref = profile.credentialRef {
            (try? keychain.loadSecret(forAccount: ref)) ?? ""
        } else {
            ""
        }
        onOpenWorkspace(profile, secret)
    }

    private func deleteSelectedProfile() {
        guard let id = selectedProfileId,
              let target = profiles.first(where: { $0.connectionId == id })
        else { return }
        if let ref = target.credentialRef {
            try? keychain.deleteSecret(forAccount: ref)
        }
        _ = try? engine.deleteProfile(connectionId: id)
        selectedProfileId = nil
        draft = AppProfileDraft()
        passwordInput = ""
        reloadProfiles()
    }

    private func runTestConnection() {
        isTesting = true
        testResult = nil
        let req = AppSessionConnectRequest(
            connectionId: draft.connectionId ?? "conn_probe",
            configRevision: 1,
            dialect: draft.dialect,
            host: draft.host,
            port: draft.port,
            username: draft.username,
            password: passwordInput,
            database: draft.defaultDatabase,
            schema: nil,
            tlsPolicy: draft.tlsPolicy,
            safetyProfile: draft.safetyProfile,
            purpose: .metadata
        )
        Task {
            let result = await engine.testConnection(req)
            await MainActor.run {
                testResult = result
                isTesting = false
            }
        }
    }
}

private extension ConnectionCenterView {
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
                reloadProfiles()
                feedbackMessage = "已导入 \(imported.count) 个连接配置（请按需补录 Keychain 密码）"
            } catch {
                feedbackMessage = error.localizedDescription
            }
        }
    }
}
