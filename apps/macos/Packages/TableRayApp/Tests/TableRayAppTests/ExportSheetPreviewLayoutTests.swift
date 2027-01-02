import AppKit
import Foundation
import SwiftUI
import Testing
@testable import TableRayApp

@Suite("Export Sheet Code Preview Layout")
struct ExportSheetPreviewLayoutTests {
    @MainActor
    @Test("AppCodePreviewBox trims only trailing newlines and keeps leading indentation")
    func trimsTrailingNewlinesOnly() {
        let csv = "id,note,amount\r\n18446744073709551615,,-42.50\r\n"
        let csvBox = AppCodePreviewBox(text: csv, minHeight: 82, maxHeight: 112)
        #expect(csvBox.displayText == "id,note,amount\r\n18446744073709551615,,-42.50")

        let json = "[\n  {\"id\":\"18446744073709551615\",\"note\":null}\n]\n"
        let jsonBox = AppCodePreviewBox(text: json, minHeight: 82, maxHeight: 112)
        #expect(jsonBox.displayText == "[\n  {\"id\":\"18446744073709551615\",\"note\":null}\n]")
        #expect(jsonBox.resolvedHeight >= 82)
        #expect(jsonBox.resolvedHeight <= 112)
    }

    @MainActor
    @Test("AppCodePreviewBox aligns short monospace lines to the top-leading edge instead of centering")
    func codePreviewBoxRendersTopLeadingAligned() throws {
        let sample = [
            "id,note,amount",
            "18446744073709551615,,-42.50",
            "2,\"\",100.00",
            "3,\"=SUM(A1:A2),\"\"中文\"\"\",0.01",
        ].joined(separator: "\r\n") + "\r\n"
        let width: CGFloat = 556
        let box = AppCodePreviewBox(text: sample, minHeight: 82, maxHeight: 112)
        let height = box.resolvedHeight

        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height),
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        window.appearance = NSAppearance(named: .aqua)
        let hostingView = NSHostingView(rootView: box.frame(width: width))
        hostingView.frame = NSRect(x: 0, y: 0, width: width, height: height)
        window.contentView = hostingView
        window.layoutIfNeeded()
        hostingView.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        window.layoutIfNeeded()
        hostingView.layoutSubtreeIfNeeded()

        let rep = try #require(hostingView.bitmapImageRepForCachingDisplay(in: hostingView.bounds))
        hostingView.cacheDisplay(in: hostingView.bounds, to: rep)

        let origin = try #require(Self.findDarkInkOrigin(in: rep))
        let scale = max(1, rep.pixelsWide / Int(width))
        let leftmostPt = origin.minX / scale
        let topmostPt = origin.minY / scale

        // Text padding is 10pt horizontal and 8pt vertical; previously centered text started > 150pt.
        #expect(leftmostPt >= 6)
        #expect(leftmostPt <= 24)
        #expect(topmostPt >= 4)
        #expect(topmostPt <= 20)
    }

    private static func findDarkInkOrigin(in rep: NSBitmapImageRep) -> (minX: Int, minY: Int)? {
        var leftmostDarkX: Int?
        var topmostDarkY: Int?
        let minX = 4
        let maxX = rep.pixelsWide - 4
        let minY = 4
        let maxY = rep.pixelsHigh - 4
        for pixelY in minY ..< maxY {
            for pixelX in minX ..< maxX {
                guard let color = rep.colorAt(x: pixelX, y: pixelY)?.usingColorSpace(.sRGB) else { continue }
                let luminance = 0.2126 * color.redComponent
                    + 0.7152 * color.greenComponent
                    + 0.0722 * color.blueComponent
                if luminance < 0.65 {
                    leftmostDarkX = leftmostDarkX.map { min($0, pixelX) } ?? pixelX
                    topmostDarkY = topmostDarkY.map { min($0, pixelY) } ?? pixelY
                }
            }
        }
        guard let leftmostDarkX, let topmostDarkY else { return nil }
        return (leftmostDarkX, topmostDarkY)
    }

    @MainActor
    @Test("ExportSheetView renders full preview section and warning callout without clipping")
    func exportSheetFitsPreviewAndCallout() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-export-sheet-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let view = ExportSheetView(
            engine: client,
            targetLabel: "sales_dev.orders",
            environmentTag: .test,
            safetyProfile: .standard,
            selectionRowCount: 1,
            loadedRowCount: 5,
            isLoadedTruncated: false,
            fullQueryDisplaySql: nil,
            supportsFullExport: true,
            onCancel: {},
            onStartExport: { _ in }
        )

        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 660, height: 616),
            styleMask: [.titled, .closable],
            backing: .buffered,
            defer: false
        )
        window.appearance = NSAppearance(named: .aqua)
        let hostingView = NSHostingView(rootView: view)
        hostingView.frame = NSRect(x: 0, y: 0, width: 660, height: 616)
        window.contentView = hostingView
        window.layoutIfNeeded()
        hostingView.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        window.layoutIfNeeded()
        hostingView.layoutSubtreeIfNeeded()

        // Verify the outer sheet scroll view does not overflow vertically in default CSV mode.
        let scrollViews = Self.findAll(ofType: NSScrollView.self, in: hostingView)
        let outerScroll = try #require(scrollViews.max(by: { $0.frame.height < $1.frame.height }))
        let docHeight = outerScroll.documentView?.frame.height ?? 0
        let clipHeight = outerScroll.contentView.bounds.height
        #expect(docHeight <= clipHeight + 2)
    }

    @MainActor
    @Test("ExportSheetView renders multi-table SQL sheet without vertical clipping")
    func multiTableExportSheetFitsWithoutClipping() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-export-multi-sheet-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let tables = ["audit_logs", "customers", "orders"].map { name in
            AppObjectIdentity(
                connectionId: "conn_my",
                configRevision: 1,
                accountContext: "root@127.0.0.1",
                database: "t05_dev",
                schema: nil,
                objectType: .table,
                objectName: name
            )
        }
        let view = ExportSheetView(
            engine: client,
            targetLabel: "t05_dev",
            engineKind: .mysql,
            environmentTag: .dev,
            safetyProfile: .standard,
            selectionRowCount: 0,
            loadedRowCount: 0,
            isLoadedTruncated: false,
            fullQueryDisplaySql: nil,
            supportsFullExport: false,
            multiTables: tables,
            initialFormatIsSql: true,
            onCancel: {},
            onStartExport: { _ in }
        )
        try assertSheetFitsVertically(view, width: 660, height: 680)
    }

    @MainActor
    private func assertSheetFitsVertically(_ view: ExportSheetView, width: CGFloat, height: CGFloat) throws {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height),
            styleMask: [.titled, .closable],
            backing: .buffered,
            defer: false
        )
        window.appearance = NSAppearance(named: .aqua)
        let hostingView = NSHostingView(rootView: view)
        hostingView.frame = NSRect(x: 0, y: 0, width: width, height: height)
        window.contentView = hostingView
        window.layoutIfNeeded()
        hostingView.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        window.layoutIfNeeded()
        hostingView.layoutSubtreeIfNeeded()

        let scrollViews = Self.findAll(ofType: NSScrollView.self, in: hostingView)
        let outerScroll = try #require(scrollViews.max(by: { $0.frame.height < $1.frame.height }))
        let docHeight = outerScroll.documentView?.frame.height ?? 0
        let clipHeight = outerScroll.contentView.bounds.height
        #expect(docHeight <= clipHeight + 2)
    }

    @MainActor
    private static func findAll<T: NSView>(ofType _: T.Type, in root: NSView) -> [T] {
        var matches: [T] = []
        if let match = root as? T {
            matches.append(match)
        }
        for sub in root.subviews {
            matches.append(contentsOf: findAll(ofType: T.self, in: sub))
        }
        return matches
    }
}
