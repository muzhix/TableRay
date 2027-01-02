import AppKit
import SwiftUI

extension ConnectionCenterView {
    var selectedProfile: AppConnectionProfile? {
        guard let selectedProfileId else { return nil }
        return profiles.first { $0.connectionId == selectedProfileId }
    }

    var filteredProfiles: [AppConnectionProfile] {
        ConnectionFormHelper.filterProfiles(
            profiles,
            scope: selectedScope,
            recentIds: runtime.recentConnectionIds,
            searchText: searchText
        )
    }

    var recentProfileCount: Int {
        let validIds = Set(profiles.map(\.connectionId))
        return runtime.recentConnectionIds.filter { validIds.contains($0) }.count
    }

    var allGroupNames: [String] {
        Array(Set(profiles.map { ConnectionFormHelper.normalizedGroupName(for: $0) })).sorted()
    }

    var currentScopeHeading: String {
        switch selectedScope {
        case .all:
            searchText.isEmpty ? "全部连接" : "搜索结果"
        case .recent:
            "最近使用"
        case let .group(name):
            name
        }
    }

    func groupedFilteredProfiles(_ items: [AppConnectionProfile]) -> [(group: String, items: [AppConnectionProfile])] {
        let grouped = Dictionary(grouping: items) { ConnectionFormHelper.normalizedGroupName(for: $0) }
        return grouped.keys.sorted().map { key in
            (group: key, items: grouped[key] ?? [])
        }
    }

    var deleteConfirmBinding: Binding<Bool> {
        Binding(
            get: { pendingDeleteProfile != nil },
            set: { if !$0 { pendingDeleteProfile = nil } }
        )
    }

    var blockedDeleteBinding: Binding<Bool> {
        Binding(
            get: { blockedDeleteProfile != nil },
            set: { if !$0 { blockedDeleteProfile = nil } }
        )
    }

    var deleteConfirmTitle: String {
        if let name = pendingDeleteProfile?.name {
            return "确认删除连接配置「\(name)」？"
        }
        return "确认删除连接配置？"
    }

    func deleteConfirmMessage(for target: AppConnectionProfile) -> String {
        let endpoint = ConnectionFormHelper.formatProfileEndpoint(target)
        var lines = [
            "目标：\(target.environmentTag.name) · \(endpoint)",
            "此操作将永久移除该连接配置，并同步从本机 Keychain 删除已保存密码，且无法撤销。不会影响目标数据库服务器上的数据。",
        ]
        if target.safetyProfile != .standard {
            lines.append("注意：当前配置启用了「\(target.safetyProfile.rawValue)」档位，请再次确认并非误删。")
        }
        return lines.joined(separator: "\n")
    }

    /// Instant single-click selection with reliable double-click workspace launch (no gesture delay or List
    /// swallowing).
    func handleCardTap(_ profile: AppConnectionProfile) {
        let now = Date()
        let isDoubleClick = lastTapProfileId == profile.connectionId
            && now.timeIntervalSince(lastTapDate) <= NSEvent.doubleClickInterval
        selectedProfileId = profile.connectionId

        if isDoubleClick {
            lastTapProfileId = nil
            lastTapDate = .distantPast
            openProfile(profile, forceNewWindow: false)
        } else {
            lastTapProfileId = profile.connectionId
            lastTapDate = now
        }
    }

    func moveSelection(delta: Int) {
        let items = filteredProfiles
        guard !items.isEmpty else { return }
        guard let currentId = selectedProfileId,
              let idx = items.firstIndex(where: { $0.connectionId == currentId })
        else {
            selectedProfileId = items.first?.connectionId
            return
        }
        let nextIndex = max(0, min(items.count - 1, idx + delta))
        selectedProfileId = items[nextIndex].connectionId
    }

    func reloadProfiles() {
        engineCatalog = engine.listEngineCatalog()
        do {
            profiles = try engine.listProfiles()
            let hasSelection = selectedProfileId.map { id in
                profiles.contains { $0.connectionId == id }
            } ?? false
            if !hasSelection {
                selectedProfileId = profiles.first?.connectionId
            }
        } catch {
            setFeedback(error.localizedDescription, tone: .error)
        }
    }

    func setFeedback(_ message: String, tone: ConnectionFeedbackTone = .neutral) {
        feedback = ConnectionFeedbackBanner(tone: tone, message: message)
    }

    func beginEdit(_ profile: AppConnectionProfile) {
        testResult = nil
        draft = ConnectionFormHelper.makeDraft(from: profile)
        passwordInput = ""
        sshPasswordInput = ""
        formResetToken = UUID()
        editorSheet = .edit(profileId: profile.connectionId)
    }

    func beginDuplicate(_ profile: AppConnectionProfile) {
        testResult = nil
        draft = ConnectionFormHelper.makeDuplicateDraft(from: profile)
        passwordInput = ""
        sshPasswordInput = ""
        formResetToken = UUID()
        editorSheet = .duplicate(sourceProfileId: profile.connectionId)
    }

    func requestDelete(_ profile: AppConnectionProfile) {
        let openCount = runtime.openWorkspaceCount(forConnectionId: profile.connectionId)
        switch ConnectionFormHelper.evaluateDeleteGuard(for: profile, openWorkspaceCount: openCount) {
        case let .blockedByOpenWorkspaces(count):
            blockedDeleteProfile = (profile: profile, count: count)
        case .requireConfirmation:
            pendingDeleteProfile = profile
        }
    }

    func performConfirmedDelete(_ target: AppConnectionProfile) {
        if let ref = target.credentialRef {
            try? keychain.deleteSecret(forAccount: ref)
        }
        if let sshRef = target.sshPolicy.credentialRef {
            try? keychain.deleteSecret(forAccount: sshRef)
        }
        _ = try? engine.deleteProfile(connectionId: target.connectionId)
        probeStatuses.removeValue(forKey: target.connectionId)
        runtime.notifyProfileDeleted(target.connectionId)
        reloadProfiles()
        setFeedback("已删除连接配置「\(target.name)」及其 Keychain 凭据", tone: .neutral)
    }

    @discardableResult
    func saveDraft() -> AppConnectionProfile? {
        do {
            var updatedDraft = draft
            updatedDraft.name = updatedDraft.name.trimmingCharacters(in: .whitespacesAndNewlines)
            switch updatedDraft.endpoint.kind {
            case .tcp:
                updatedDraft.host = updatedDraft.host.trimmingCharacters(in: .whitespacesAndNewlines)
                updatedDraft.username = updatedDraft.username.trimmingCharacters(in: .whitespacesAndNewlines)
            case .localFile:
                updatedDraft.filePath = updatedDraft.filePath.trimmingCharacters(in: .whitespacesAndNewlines)
                if updatedDraft.safetyProfile == .readOnlyGuard {
                    updatedDraft.openReadOnly = true
                    updatedDraft.createIfMissing = false
                }
            case .cloudHttp:
                updatedDraft.endpointUrl = updatedDraft.endpointUrl.trimmingCharacters(in: .whitespacesAndNewlines)
                updatedDraft.username = updatedDraft.username.trimmingCharacters(in: .whitespacesAndNewlines)
            }
            if updatedDraft.endpoint.kind != .localFile, !passwordInput.isEmpty {
                let credRef = updatedDraft.credentialRef ?? "cred_\(UUID().uuidString.lowercased())"
                try keychain.saveSecret(passwordInput, forAccount: credRef)
                updatedDraft.credentialRef = credRef
            }
            try persistSshSecretIfNeeded(into: &updatedDraft)
            let saved = try engine.saveProfile(updatedDraft)
            passwordInput = ""
            sshPasswordInput = ""
            if saved.revisionIncremented {
                probeStatuses.removeValue(forKey: saved.profile.connectionId)
            }
            reloadProfiles()
            selectedProfileId = saved.profile.connectionId
            runtime.notifyProfileUpdated(saved.profile, revisionIncremented: saved.revisionIncremented)
            setFeedback(
                saved.revisionIncremented
                    ? "已保存「\(saved.profile.name)」（配置修订号递增至 r\(saved.profile.configRevision)）"
                    : "已保存展示字段「\(saved.profile.name)」（修订号保持 r\(saved.profile.configRevision)）",
                tone: .neutral
            )
            return saved.profile
        } catch {
            setFeedback(error.localizedDescription, tone: .error)
            return nil
        }
    }

    func saveAndConnectFromSheet() {
        let typedPassword = passwordInput
        let typedSshPassword = sshPasswordInput
        guard let profile = saveDraft() else { return }
        editorSheet = nil
        openProfile(
            profile,
            typedPassword: typedPassword,
            typedSshPassword: typedSshPassword,
            forceNewWindow: false
        )
    }

    private func persistSshSecretIfNeeded(into draft: inout AppProfileDraft) throws {
        guard !sshPasswordInput.isEmpty,
              case let .openSsh(bHost, bPort, bUser, idFile, existingRef) = draft.sshPolicy else { return }
        let sshRef = existingRef ?? "ssh_cred_\(UUID().uuidString.lowercased())"
        try keychain.saveSecret(sshPasswordInput, forAccount: sshRef)
        draft.sshPolicy = .openSsh(
            bastionHost: bHost,
            bastionPort: bPort,
            bastionUser: bUser,
            identityFile: idFile,
            credentialRef: sshRef
        )
    }

    private nonisolated static func resolveSecrets(
        dbTyped: String,
        dbRef: String?,
        sshTyped: String,
        sshRef: String?,
        keychain: any KeychainStoring
    ) throws -> (db: String, ssh: String?) {
        let dbSec = try ConnectionFormHelper.resolveActionPassword(
            typedPassword: dbTyped,
            credentialRef: dbRef,
            keychain: keychain
        )
        let sshSec = try ConnectionFormHelper.resolveActionPassword(
            typedPassword: sshTyped,
            credentialRef: sshRef,
            keychain: keychain
        )
        return (dbSec, sshSec.isEmpty ? nil : sshSec)
    }

    func disconnectProfile(_ profile: AppConnectionProfile) {
        let count = runtime.requestCloseWorkspaces(forConnectionId: profile.connectionId)
        if count > 0, runtime.openWorkspaceCount(forConnectionId: profile.connectionId) == 0 {
            setFeedback("已断开并关闭「\(profile.name)」工作窗口", tone: .neutral)
        }
    }

    func openProfile(
        _ profile: AppConnectionProfile,
        typedPassword: String = "",
        typedSshPassword: String = "",
        forceNewWindow: Bool
    ) {
        if !forceNewWindow, runtime.focusFirstWorkspace(forConnectionId: profile.connectionId) { return }
        let store = keychain
        Task {
            do {
                let secrets = try await Task.detached(priority: .userInitiated) {
                    try Self.resolveSecrets(
                        dbTyped: typedPassword,
                        dbRef: profile.credentialRef,
                        sshTyped: typedSshPassword,
                        sshRef: profile.sshPolicy.credentialRef,
                        keychain: store
                    )
                }.value
                await MainActor.run {
                    onOpenWorkspace(profile, secrets.db, secrets.ssh, forceNewWindow)
                }
            } catch {
                await MainActor.run {
                    probeStatuses[profile.connectionId] = .failed(kind: .auth, summary: error.localizedDescription)
                    setFeedback("读取 Keychain 密码失败：\(error.localizedDescription)", tone: .error)
                }
            }
        }
    }

    func runFormTestConnection() {
        isTesting = true
        testResult = nil
        let typedPassword = passwordInput
        let typedSshPassword = sshPasswordInput
        let currentDraft = draft
        let targetConnectionId = currentDraft.connectionId
        let store = keychain
        if let targetConnectionId { probeStatuses[targetConnectionId] = .testing }
        Task {
            do {
                let secrets = try await Task.detached(priority: .userInitiated) {
                    try Self.resolveSecrets(
                        dbTyped: typedPassword,
                        dbRef: currentDraft.credentialRef,
                        sshTyped: typedSshPassword,
                        sshRef: currentDraft.sshPolicy.credentialRef,
                        keychain: store
                    )
                }.value
                let req = ConnectionFormHelper.makeProbeRequest(
                    draft: currentDraft,
                    password: secrets.db,
                    sshPassword: secrets.ssh
                )
                let result = await engine.testConnection(req)
                await MainActor.run {
                    testResult = result
                    isTesting = false
                    if let targetConnectionId {
                        probeStatuses[targetConnectionId] = result.isOk
                            ? .succeeded(serverVersion: result.serverVersion)
                            : .failed(kind: result.failureKind, summary: result.summary)
                    }
                }
            } catch {
                await MainActor.run {
                    isTesting = false
                    let failure = ConnectionFormHelper.keychainFailureTestResult(error)
                    testResult = failure
                    if let targetConnectionId {
                        probeStatuses[targetConnectionId] = .failed(kind: .auth, summary: failure.summary)
                    }
                }
            }
        }
    }

    func runQuickTestConnection(for profile: AppConnectionProfile) {
        isTesting = true
        probeStatuses[profile.connectionId] = .testing
        setFeedback("正在校验「\(profile.name)」连通性…", tone: .testing)
        let profileDraft = ConnectionFormHelper.makeDraft(from: profile)
        let store = keychain
        Task {
            do {
                let secrets = try await Task.detached(priority: .userInitiated) {
                    try Self.resolveSecrets(
                        dbTyped: "",
                        dbRef: profile.credentialRef,
                        sshTyped: "",
                        sshRef: profile.sshPolicy.credentialRef,
                        keychain: store
                    )
                }.value
                let req = ConnectionFormHelper.makeProbeRequest(
                    draft: profileDraft,
                    password: secrets.db,
                    sshPassword: secrets.ssh
                )
                let result = await engine.testConnection(req)
                await MainActor.run {
                    isTesting = false
                    if result.isOk {
                        probeStatuses[profile.connectionId] = .succeeded(serverVersion: result.serverVersion)
                        let ver = result.serverVersion.map { " · \($0)" } ?? ""
                        setFeedback("「\(profile.name)」连通性校验通过\(ver)", tone: .success)
                    } else {
                        let status = ConnectionProbeStatus.failed(kind: result.failureKind, summary: result.summary)
                        probeStatuses[profile.connectionId] = status
                        setFeedback(
                            "「\(profile.name)」\(result.failureKind?.rawValue ?? "连接失败")：\(result.summary)",
                            tone: status.isFailureWarningTone ? .warning : .error
                        )
                    }
                }
            } catch {
                await MainActor.run {
                    isTesting = false
                    probeStatuses[profile.connectionId] = .failed(kind: .auth, summary: error.localizedDescription)
                    setFeedback("「\(profile.name)」读取 Keychain 失败：\(error.localizedDescription)", tone: .error)
                }
            }
        }
    }
}
