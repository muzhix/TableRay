import AppKit
import Foundation
import Testing
@testable import TableRayApp

@Suite("M0/M1 Foundation, Channel Isolation, S2 FFI & S4 Wide Grid Benchmarks")
struct FoundationTests {
    @Test("Debug, Beta, and Release channels isolate Bundle ID, Keychain Service, and Data Dir")
    func channelIsolationIsDisjoint() {
        let base = URL(fileURLWithPath: "/tmp/tableray-channel-test", isDirectory: true)
        let debug = ChannelEnvironment.defaults(for: .debug, applicationSupportBaseURL: base)
        let beta = ChannelEnvironment.defaults(for: .beta, applicationSupportBaseURL: base)
        let release = ChannelEnvironment.defaults(for: .release, applicationSupportBaseURL: base)

        let bundleIds = Set([debug.bundleIdentifier, beta.bundleIdentifier, release.bundleIdentifier])
        let keychains = Set([debug.keychainService, beta.keychainService, release.keychainService])
        let dirs = Set([debug.dataDirName, beta.dataDirName, release.dataDirName])

        #expect(bundleIds.count == 3)
        #expect(keychains.count == 3)
        #expect(dirs.count == 3)
    }

    @Test("AppAssets safely falls back to SF Symbols when Bundle.main lacks .app resources")
    func appAssetsFallbackSafety() {
        let art = AppAssets.artworkImage()
        #expect(art.size.width > 0)

        for state in MenuBarStatusState.allCases {
            let icon = AppAssets.menuBarTemplateImage(for: state)
            #expect(icon.isTemplate)
            #expect(icon.size == NSSize(width: 18, height: 18))
            #expect(icon.accessibilityDescription != nil)
        }
    }

    @Test("S2 Cross-FFI Benchmark: 100k x 20 batch decode P95 <= 40 ms")
    func spikeS2CrossFfiBatchBenchmark() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-s2-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        #expect(client.ping().hasPrefix("tableray_ffi_v1:"))
        let meta = client.engineMetadata()
        #expect(meta.driverSummaries.count == 2)

        #if DEBUG
            // Debug keeps the relaxed 80 ms budget, but P95 needs enough samples.
            // Three rounds made P95 identical to Max, so one cold/noisy GitHub runner
            // sample failed the gate even when P50 stayed near 36 ms.
            let rounds = 20
            let budgetMs = 80.0
        #else
            let rounds = 20
            let budgetMs = 40.0
        #endif
        let report = try await client.runSyntheticStreamBenchmark(
            totalRows: 100_000,
            columnCount: 20,
            rounds: rounds,
            warmupRounds: 1
        )
        let summary = String(
            format: "[S2-Swift] 100k x 20 (%d rounds): first P50=%.2fms P95=%.2fms Max=%.2fms | full P50=%.2fms",
            report.rounds,
            report.firstBatchP50Ms,
            report.firstBatchP95Ms,
            report.firstBatchMaxMs,
            report.fullStreamP50Ms
        )
        print(summary)
        #expect(report.firstBatchP95Ms <= budgetMs)
    }

    @MainActor
    @Test("S4 NSTableView Benchmark: 200 cols x 100k rows + 8 MiB Unloaded scroll P95 <= 20 ms")
    func spikeS4WideGridScrollBenchmark() {
        let scrollView = NSScrollView(frame: NSRect(x: 0, y: 0, width: 1280, height: 720))
        scrollView.wantsLayer = true
        let tableView = NSTableView(frame: scrollView.bounds)
        tableView.wantsLayer = true
        tableView.rowHeight = SemanticTokens.comfortableRowHeight
        tableView.usesAutomaticRowHeights = false
        tableView.allowsColumnReordering = false
        tableView.intercellSpacing = NSSize(width: 4, height: 0)

        let dataSource = SyntheticWideTableDataSource(rowCount: 100_000, colCount: 200)
        for colIdx in 0 ..< 200 {
            let col = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("c_\(colIdx)"))
            col.width = 110
            col.title = "col_\(colIdx)"
            tableView.addTableColumn(col)
        }
        tableView.dataSource = dataSource
        tableView.delegate = dataSource
        scrollView.documentView = tableView
        tableView.reloadData()
        tableView.layoutSubtreeIfNeeded()

        var frameTimesMs: [Double] = []
        frameTimesMs.reserveCapacity(180)
        for step in 0 ..< 180 {
            let startTime = ContinuousClock.now
            let yOffset = CGFloat((step * 84) % 2_000_000)
            let xOffset = CGFloat(((step / 15) * 220) % 18000)
            scrollView.contentView.scroll(to: NSPoint(x: xOffset, y: yOffset))
            scrollView.reflectScrolledClipView(scrollView.contentView)
            tableView.layoutSubtreeIfNeeded()
            let elapsed = startTime.duration(to: .now)
            let elapsedMs = Double(elapsed.components.seconds) * 1000.0
                + Double(elapsed.components.attoseconds) / 1e15
            frameTimesMs.append(elapsedMs)
        }

        frameTimesMs.sort()
        let p50 = frameTimesMs[frameTimesMs.count / 2]
        let p95Index = min(frameTimesMs.count - 1, Int(ceil(Double(frameTimesMs.count) * 0.95)) - 1)
        let p95 = frameTimesMs[p95Index]
        let maxMs = frameTimesMs.last ?? 0
        print(
            String(
                format: "[S4-NSTableView] 200 cols x 100k rows (180 frames): P50=%.2fms P95=%.2fms Max=%.2fms",
                p50,
                p95,
                maxMs
            )
        )
        #expect(p95 <= 20.0)
        #expect(maxMs <= 100.0)
    }
}

@MainActor
private final class SyntheticWideTableDataSource: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    let rowCount: Int
    let colCount: Int

    init(rowCount: Int, colCount: Int) {
        self.rowCount = rowCount
        self.colCount = colCount
    }

    func numberOfRows(in _: NSTableView) -> Int {
        rowCount
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard let tableColumn else { return nil }
        let colIndex = tableView.column(withIdentifier: tableColumn.identifier)
        if colIndex >= 0 {
            let colRect = tableView.rect(ofColumn: colIndex)
            let visibleX = tableView.visibleRect.insetBy(dx: -240, dy: 0)
            if !colRect.intersects(visibleX) {
                return nil
            }
        }
        let colId = tableColumn.identifier
        let cellId = NSUserInterfaceItemIdentifier("WideCell")
        let field: NSTextField
        if let reused = tableView.makeView(withIdentifier: cellId, owner: nil) as? NSTextField {
            field = reused
        } else {
            field = NSTextField(labelWithString: "")
            field.identifier = cellId
            field.lineBreakMode = .byTruncatingTail
            field.usesSingleLineMode = true
            field.maximumNumberOfLines = 1
            field.font = SemanticTokens.monoCellNSFont
        }

        if colId.rawValue == "c_5" || colId.rawValue == "c_50" || colId.rawValue == "c_150" {
            field.stringValue = "已省略 (8.0 MiB · 点击加载)"
        } else {
            field.stringValue = "\(colId.rawValue)#\(row)"
        }
        return field
    }
}
