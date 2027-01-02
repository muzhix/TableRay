import AppKit
import Foundation
import Testing
@testable import TableRayApp

@MainActor
private final class SpyOriginalWindowDelegate: NSObject, NSWindowDelegate {
    var allowClose = true
    var shouldCloseCallCount = 0
    var willCloseCallCount = 0
    var didResizeCallCount = 0

    func windowShouldClose(_: NSWindow) -> Bool {
        shouldCloseCallCount += 1
        return allowClose
    }

    func windowWillClose(_: Notification) {
        willCloseCallCount += 1
    }

    func windowDidResize(_: Notification) {
        didResizeCallCount += 1
    }
}

@Suite("Workspace Window Close, Delegate Forwarding & Isolated Disconnect")
struct WorkspaceWindowCloseTests {
    private static let mysqlProfile = AppConnectionProfile(
        connectionId: "conn_mysql_test",
        name: "mysql test",
        groupName: "TEST",
        environmentTag: .test,
        safetyProfile: .standard,
        engineKind: .mysql,
        host: "127.0.0.1",
        port: 13306,
        username: "root",
        defaultDatabase: nil,
        timezonePolicy: nil,
        tlsPolicy: .disabled,
        credentialRef: "cred_mysql",
        configRevision: 1,
        updatedAt: "2026-12-30T00:00:00Z"
    )

    private static let pgProfile = AppConnectionProfile(
        connectionId: "conn_pg_test",
        name: "postgresql test",
        groupName: "TEST",
        environmentTag: .test,
        safetyProfile: .standard,
        engineKind: .postgres,
        host: "127.0.0.1",
        port: 15432,
        username: "postgres",
        defaultDatabase: nil,
        timezonePolicy: nil,
        tlsPolicy: .disabled,
        credentialRef: "cred_pg",
        configRevision: 1,
        updatedAt: "2026-12-30T00:00:00Z"
    )

    @MainActor
    private static func makeTestWindow(delegate: any NSWindowDelegate) -> NSWindow {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 640, height: 480),
            styleMask: [.titled, .closable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.isReleasedWhenClosed = false
        window.delegate = delegate
        return window
    }

    @Test("Closing MySQL window unregisters it, updates Dock menu, forwards SwiftUI delegate, and keeps PG alive")
    @MainActor
    func closeSingleConnectionWindowIsolatesOtherWorkspaces() {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-win-close-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let runtime = AppRuntime(channelEnv: ChannelEnvironment.defaults(
            for: .debug,
            applicationSupportBaseURL: tempDir
        ))

        guard case let .openedNew(mysqlId) = runtime.openOrFocusWorkspace(
                  profile: Self.mysqlProfile,
                  password: ""
              ),
              case let .openedNew(pgId) = runtime.openOrFocusWorkspace(
                  profile: Self.pgProfile,
                  password: ""
              )
        else {
            Issue.record("Expected both MySQL and PostgreSQL workspaces to open")
            return
        }

        let mysqlOriginal = SpyOriginalWindowDelegate()
        let pgOriginal = SpyOriginalWindowDelegate()
        let mysqlWindow = Self.makeTestWindow(delegate: mysqlOriginal)
        let pgWindow = Self.makeTestWindow(delegate: pgOriginal)

        runtime.bindWindow(mysqlWindow, for: mysqlId)
        runtime.bindWindow(pgWindow, for: pgId)

        let mysqlController = runtime.workspaceEntry(for: mysqlId)?.controller
        let pgController = runtime.workspaceEntry(for: pgId)?.controller

        // Forwarded delegate selectors remain reachable through the proxy.
        #expect(mysqlWindow.delegate?.responds(to: #selector(NSWindowDelegate.windowDidResize(_:))) == true)
        mysqlWindow.delegate?.windowDidResize?(Notification(name: NSWindow.didResizeNotification, object: mysqlWindow))
        #expect(mysqlOriginal.didResizeCallCount == 1)

        // Closing MySQL via Connection Center / disconnect action closes only MySQL.
        let closedCount = runtime.requestCloseWorkspaces(forConnectionId: Self.mysqlProfile.connectionId)
        #expect(closedCount == 1)
        #expect(mysqlOriginal.shouldCloseCallCount == 1)
        #expect(mysqlOriginal.willCloseCallCount == 1)
        #expect(mysqlWindow.delegate === mysqlOriginal)

        #expect(runtime.openWorkspaceCount(forConnectionId: Self.mysqlProfile.connectionId) == 0)
        #expect(!runtime.activeConnectionIds.contains(Self.mysqlProfile.connectionId))
        #expect(mysqlController?.isClosing == true)

        // PostgreSQL workspace stays open and untouched.
        #expect(runtime.openWorkspaceCount(forConnectionId: Self.pgProfile.connectionId) == 1)
        #expect(runtime.activeConnectionIds.contains(Self.pgProfile.connectionId))
        #expect(pgController?.isClosing == false)
        #expect(pgOriginal.willCloseCallCount == 0)

        let dockTitles = runtime.buildDockMenu().items.map(\.title)
        #expect(!dockTitles.contains("测试 · mysql test"))
        #expect(dockTitles.contains("测试 · postgresql test"))

        // Clean up PG window too via native red-button performClose.
        pgWindow.performClose(nil)
        #expect(pgOriginal.willCloseCallCount == 1)
        #expect(runtime.openWorkspaces.isEmpty)
        #expect(pgController?.isClosing == true)
    }

    @Test("Re-binding after SwiftUI reassigns NSWindow.delegate preserves new delegate without cycle")
    @MainActor
    func rebindPreservesReplacedDelegate() {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-win-rebind-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let runtime = AppRuntime(channelEnv: ChannelEnvironment.defaults(
            for: .debug,
            applicationSupportBaseURL: tempDir
        ))
        guard case let .openedNew(instanceId) = runtime.openOrFocusWorkspace(
            profile: Self.mysqlProfile,
            password: ""
        ) else {
            Issue.record("Expected workspace launch")
            return
        }

        let firstDelegate = SpyOriginalWindowDelegate()
        let secondDelegate = SpyOriginalWindowDelegate()
        let window = Self.makeTestWindow(delegate: firstDelegate)

        runtime.bindWindow(window, for: instanceId)
        window.delegate = secondDelegate
        runtime.bindWindow(window, for: instanceId)

        window.performClose(nil)
        #expect(firstDelegate.willCloseCallCount == 0)
        #expect(secondDelegate.willCloseCallCount == 1)
        #expect(runtime.openWorkspaces.isEmpty)
    }

    @Test("Fallback disconnect cleans up unbound workspace entries and closes sessions idempotently")
    @MainActor
    func fallbackDisconnectAndIdempotentSessionCleanup() async {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-win-fallback-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let runtime = AppRuntime(channelEnv: ChannelEnvironment.defaults(
            for: .debug,
            applicationSupportBaseURL: tempDir
        ))
        guard case let .openedNew(instanceId) = runtime.openOrFocusWorkspace(
                  profile: Self.mysqlProfile,
                  password: ""
              ),
              let controller = runtime.workspaceEntry(for: instanceId)?.controller
        else {
            Issue.record("Expected workspace launch")
            return
        }

        var sqlTab = SqlTabDocumentState(title: "查询 1", databaseName: "app")
        sqlTab.sessionId = 999_001
        sqlTab.isRunning = true
        _ = controller.tabRegistry.appendSqlTab(sqlTab)

        let closed = runtime.requestCloseWorkspaces(forConnectionId: Self.mysqlProfile.connectionId)
        #expect(closed == 1)
        #expect(runtime.openWorkspaces.isEmpty)
        #expect(controller.isClosing == true)

        await controller.closeAllSessions()
        await controller.closeAllSessions()

        #expect(controller.metadataSessionId == nil)
        #expect(controller.browseSessionId == nil)
        #expect(controller.sqlTabs.first?.sessionId == nil)
        #expect(controller.sqlTabs.first?.isRunning == false)
    }
}
