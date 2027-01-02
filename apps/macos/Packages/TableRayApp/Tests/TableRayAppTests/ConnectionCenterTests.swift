import Foundation
import Testing
@testable import TableRayApp

@Suite("Connection Center Launcher, Delete Guard & Multi-Window AppRuntime")
struct ConnectionCenterRedesignTests {
    private static let devProfile = AppConnectionProfile(
        connectionId: "conn_dev",
        name: "local-dev",
        groupName: "",
        environmentTag: .dev,
        safetyProfile: .standard,
        engineKind: .mysql,
        host: "127.0.0.1",
        port: 3306,
        username: "root",
        defaultDatabase: "app_dev",
        timezonePolicy: nil,
        tlsPolicy: .disabled,
        credentialRef: "cred_dev",
        configRevision: 1,
        updatedAt: "2026-12-27T00:00:00Z"
    )

    private static let prodProfile = AppConnectionProfile(
        connectionId: "conn_prod",
        name: "prod-analytics",
        groupName: "线上只读",
        environmentTag: .prod,
        safetyProfile: .readOnlyGuard,
        engineKind: .postgres,
        host: "10.0.2.15",
        port: 5432,
        username: "ro_user",
        defaultDatabase: "analytics",
        timezonePolicy: nil,
        tlsPolicy: .verifyFull(customCaPem: nil),
        credentialRef: "cred_prod",
        configRevision: 3,
        updatedAt: "2026-12-27T00:00:00Z"
    )

    @Test("Launcher filters by recent order, group scope, and host/name search")
    func launcherFilteringScopes() {
        let all = [Self.devProfile, Self.prodProfile]

        let recent = ConnectionFormHelper.filterProfiles(
            all,
            scope: .recent,
            recentIds: ["conn_prod", "conn_dev"],
            searchText: ""
        )
        #expect(recent.map(\.connectionId) == ["conn_prod", "conn_dev"])

        let byHost = ConnectionFormHelper.filterProfiles(all, scope: .all, recentIds: [], searchText: "10.0.2")
        #expect(byHost.map(\.connectionId) == ["conn_prod"])

        let byGroup = ConnectionFormHelper.filterProfiles(all, scope: .group("默认分组"), recentIds: [], searchText: "")
        #expect(byGroup.map(\.connectionId) == ["conn_dev"])
    }

    @Test("Delete guard blocks open workspaces, elevates non-standard profiles, and strips secrets on duplicate")
    func deleteGuardAndDuplicateDraft() {
        #expect(
            ConnectionFormHelper.evaluateDeleteGuard(for: Self.devProfile, openWorkspaceCount: 1)
                == .blockedByOpenWorkspaces(count: 1)
        )
        #expect(
            ConnectionFormHelper.evaluateDeleteGuard(for: Self.devProfile, openWorkspaceCount: 0)
                == .requireConfirmation(requiresElevatedWarning: false)
        )
        #expect(
            ConnectionFormHelper.evaluateDeleteGuard(for: Self.prodProfile, openWorkspaceCount: 0)
                == .requireConfirmation(requiresElevatedWarning: true)
        )

        let duplicate = ConnectionFormHelper.makeDuplicateDraft(from: Self.prodProfile)
        #expect(duplicate.connectionId == nil)
        #expect(duplicate.credentialRef == nil)
        #expect(duplicate.name == "prod-analytics 副本")
        #expect(duplicate.host == "10.0.2.15")
    }

    @Test("ConnectionProbeStatus distinguishes passed, failed, and permission-warning states")
    func connectionProbeStatusLabelsAndTones() {
        let passed = ConnectionProbeStatus.succeeded(serverVersion: "8.4.13")
        #expect(passed.shortLabel == "已连通 · 8.4.13")
        #expect(!passed.isFailureWarningTone)

        let authFail = ConnectionProbeStatus.failed(kind: .auth, summary: "Access denied")
        #expect(!authFail.isFailureWarningTone)
        #expect(authFail.shortLabel == AppConnectionTestFailureKind.auth.rawValue)

        let permFail = ConnectionProbeStatus.failed(kind: .permission, summary: "Missing SELECT")
        #expect(permFail.isFailureWarningTone)
        #expect(permFail.shortLabel == AppConnectionTestFailureKind.permission.rawValue)
    }

    @Test("AppRuntime deduplicates same-connection launches and allows explicit forceNewWindow")
    @MainActor
    func runtimeMultiWindowLaunch() {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-rt-launch-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let runtime = AppRuntime(channelEnv: ChannelEnvironment.defaults(
            for: .debug,
            applicationSupportBaseURL: tempDir
        ))
        var payloads: [WorkspaceWindowLaunchPayload] = []
        runtime.openWorkspaceWindowHandler = { payloads.append($0) }

        guard case let .openedNew(firstId) = runtime.openOrFocusWorkspace(
            profile: Self.devProfile,
            password: "",
            forceNewWindow: false
        ) else {
            Issue.record("Expected first launch to open a new workspace window")
            return
        }
        #expect(payloads.count == 1)
        #expect(runtime.openOrFocusWorkspace(profile: Self.devProfile, password: "", forceNewWindow: false)
            == .focusedExisting(firstId))

        guard case let .openedNew(secondId) = runtime.openOrFocusWorkspace(
            profile: Self.devProfile,
            password: "",
            forceNewWindow: true
        ) else {
            Issue.record("Expected forceNewWindow to open a second window")
            return
        }
        #expect(secondId != firstId)
        #expect(runtime.openWorkspaceCount(forConnectionId: "conn_dev") == 2)

        runtime.unregisterWorkspace(instanceId: firstId)
        runtime.unregisterWorkspace(instanceId: secondId)
        #expect(runtime.openWorkspaceCount(forConnectionId: "conn_dev") == 0)
    }

    @Test("AppRuntime propagates display edits silently, warns on revision bumps, and builds Dock menu")
    @MainActor
    func runtimeProfileSyncAndDockMenu() {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-rt-sync-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let runtime = AppRuntime(channelEnv: ChannelEnvironment.defaults(
            for: .debug,
            applicationSupportBaseURL: tempDir
        ))
        guard case let .openedNew(instanceId) = runtime.openOrFocusWorkspace(
            profile: Self.devProfile,
            password: "",
            forceNewWindow: false
        ) else {
            Issue.record("Expected workspace launch")
            return
        }

        let renamed = Self.makeDevProfile(name: "local-dev-renamed", revision: 1)
        runtime.notifyProfileUpdated(renamed, revisionIncremented: false)
        #expect(runtime.workspaceEntry(for: instanceId)?.controller.profile.name == "local-dev-renamed")
        #expect(runtime.workspaceEntry(for: instanceId)?.controller.pendingRevisionUpdateBanner == nil)

        let bumped = Self.makeDevProfile(name: "local-dev-renamed", revision: 2)
        runtime.notifyProfileUpdated(bumped, revisionIncremented: true)
        #expect(runtime.workspaceEntry(for: instanceId)?.controller.pendingRevisionUpdateBanner?.contains("r2") == true)

        let dockTitles = runtime.buildDockMenu().items.map(\.title)
        #expect(dockTitles.contains("显示连接中心"))
        #expect(dockTitles.contains("开发 · local-dev-renamed"))

        runtime.unregisterWorkspace(instanceId: instanceId)
    }

    private static func makeDevProfile(name: String, revision: UInt64) -> AppConnectionProfile {
        AppConnectionProfile(
            connectionId: "conn_dev",
            name: name,
            groupName: "",
            environmentTag: .dev,
            safetyProfile: .standard,
            engineKind: .mysql,
            host: "127.0.0.1",
            port: 3306,
            username: "root",
            defaultDatabase: "app_dev",
            timezonePolicy: nil,
            tlsPolicy: .disabled,
            credentialRef: "cred_dev",
            configRevision: revision,
            updatedAt: "2026-12-27T00:00:00Z"
        )
    }
}
