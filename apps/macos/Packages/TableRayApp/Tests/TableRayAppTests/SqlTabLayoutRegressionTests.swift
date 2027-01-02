import AppKit
import Foundation
import SwiftUI
import Testing
@testable import TableRayApp

@Suite("SQL Tab Workspace Layout Regression")
struct SqlTabLayoutRegressionTests {
    @MainActor
    @Test("Opening a SQL tab preserves sidebar and tab bar geometry with clipped layer-backed editor views")
    func sqlTabPreservesSidebarAndTabBarGeometry() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-sql-layout-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let (window, hostingView) = try Self.makeHostedWorkspaceWithSqlTab(dataDir: tempDir)
        _ = window
        let container = try #require(Self.findFirst(ofType: SqlEditorContainerNSView.self, in: hostingView))
        let rectInWindow = container.convert(container.bounds, to: hostingView)

        // Sidebar sits on the left (~220pt) and WorkspaceTabBar sits above (~32pt).
        #expect(rectInWindow.minX >= 190)
        #expect(rectInWindow.width <= 1440 - 190)
        #expect(rectInWindow.height <= 900 - 30)

        // Guard against macOS 14+ clipsToBounds=false overdraw into sidebar and tab bar.
        #expect(container.clipsToBounds)
        #expect(container.wantsLayer)
        #expect(container.gutterView.clipsToBounds)
        #expect(container.gutterView.wantsLayer)
        #expect(container.scrollView.clipsToBounds)
        #expect(container.scrollView.wantsLayer)
    }

    @MainActor
    private static func makeHostedWorkspaceWithSqlTab(
        dataDir: URL
    ) throws -> (NSWindow, NSHostingView<ConnectedWorkspaceView>) {
        let client = try EngineClient(dataDir: dataDir)
        let saved = try client.saveProfile(
            AppProfileDraft(
                name: "Local Dev",
                groupName: "Dev",
                environmentTag: .dev,
                safetyProfile: .standard,
                engineKind: .mysql,
                host: "127.0.0.1",
                port: 3306,
                username: "root",
                defaultDatabase: "demo",
                tlsPolicy: .disabled
            )
        )
        let controller = ConnectedWorkspaceController(profile: saved.profile, password: "", engine: client)
        _ = controller.tabRegistry.appendSqlTab(SqlTabDocumentState(title: "查询 1", databaseName: "demo"))

        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1440, height: 900),
            styleMask: [.titled, .closable, .resizable],
            backing: .buffered,
            defer: false
        )
        let hostingView = NSHostingView(
            rootView: ConnectedWorkspaceView(controller: controller, onShowConnectionCenter: {})
        )
        hostingView.frame = NSRect(x: 0, y: 0, width: 1440, height: 900)
        window.contentView = hostingView
        window.layoutIfNeeded()
        hostingView.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        window.layoutIfNeeded()
        hostingView.layoutSubtreeIfNeeded()
        return (window, hostingView)
    }

    @MainActor
    @Test("SqlLineNumberGutterView clamps oversized dirtyRect to bounds when drawing")
    func gutterDrawClampsOversizedDirtyRectToBounds() throws {
        let gutter = SqlLineNumberGutterView(frame: NSRect(x: 0, y: 0, width: 42, height: 200))
        let rep = try #require(
            NSBitmapImageRep(
                bitmapDataPlanes: nil,
                pixelsWide: 200,
                pixelsHigh: 200,
                bitsPerSample: 8,
                samplesPerPixel: 4,
                hasAlpha: true,
                isPlanar: false,
                colorSpaceName: .deviceRGB,
                bytesPerRow: 0,
                bitsPerPixel: 0
            )
        )
        let ctx = try #require(NSGraphicsContext(bitmapImageRep: rep))
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = ctx
        NSColor.clear.setFill()
        NSRect(x: 0, y: 0, width: 200, height: 200).fill()

        // Simulate AppKit passing an unclipped dirtyRect larger than gutter.bounds.
        gutter.draw(NSRect(x: -100, y: -40, width: 300, height: 300))
        NSGraphicsContext.restoreGraphicsState()

        // Pixels outside gutter.bounds (e.g., x = 100) must remain completely transparent.
        let outsidePixel = rep.colorAt(x: 100, y: 100)
        #expect((outsidePixel?.alphaComponent ?? 1) == 0)
    }

    @MainActor
    private static func findFirst<T: NSView>(ofType _: T.Type, in root: NSView) -> T? {
        if let match = root as? T { return match }
        for sub in root.subviews {
            if let found = findFirst(ofType: T.self, in: sub) {
                return found
            }
        }
        return nil
    }
}
