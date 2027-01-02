import AppKit
import Foundation
import SwiftUI
import XCTest
@testable import TableRayApp

private struct ContrastTokenPair {
    let name: String
    let background: Color
    let foreground: Color
}

@MainActor
final class AppearanceAndSettingsTests: XCTestCase {
    func testAppearanceControllerSixCellMappingMatrix() {
        XCTAssertNil(
            AppearanceController.resolvedNSAppearanceName(for: .system, increaseContrast: false)
        )
        XCTAssertNil(
            AppearanceController.resolvedNSAppearanceName(for: .system, increaseContrast: true)
        )
        XCTAssertEqual(
            AppearanceController.resolvedNSAppearanceName(for: .light, increaseContrast: false),
            .aqua
        )
        XCTAssertEqual(
            AppearanceController.resolvedNSAppearanceName(for: .light, increaseContrast: true),
            .accessibilityHighContrastAqua
        )
        XCTAssertEqual(
            AppearanceController.resolvedNSAppearanceName(for: .dark, increaseContrast: false),
            .darkAqua
        )
        XCTAssertEqual(
            AppearanceController.resolvedNSAppearanceName(for: .dark, increaseContrast: true),
            .accessibilityHighContrastDarkAqua
        )
    }

    func testPreferencesStoreChannelIsolation() {
        let suiteName = "app.tableray.tests.prefs.iso.\(UUID().uuidString)"
        guard let defaults = UserDefaults(suiteName: suiteName) else {
            XCTFail("Failed to create isolated UserDefaults suite")
            return
        }
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let debugEnv = ChannelEnvironment.defaults(for: .debug)
        let releaseEnv = ChannelEnvironment.defaults(for: .release)

        let debugStore = AppPreferencesStore(
            channelEnv: debugEnv,
            userDefaults: defaults,
            applySideEffects: false
        )
        let releaseStore = AppPreferencesStore(
            channelEnv: releaseEnv,
            userDefaults: defaults,
            applySideEffects: false
        )

        debugStore.appearanceMode = .dark
        debugStore.menuBarVisibility = .always
        debugStore.hideConnectionCenterOnWorkspaceOpen = true

        let reloadedRelease = AppPreferencesStore(
            channelEnv: releaseEnv,
            userDefaults: defaults,
            applySideEffects: false
        )
        XCTAssertEqual(reloadedRelease.appearanceMode, .system)
        XCTAssertEqual(reloadedRelease.menuBarVisibility, .whenMinimized)
        XCTAssertFalse(reloadedRelease.hideConnectionCenterOnWorkspaceOpen)
        XCTAssertEqual(releaseStore.storageKey("appearanceMode"), "app.tableray.TableRay.prefs.appearanceMode")
    }

    func testPreferencesStorePersistenceAndClamping() {
        let suiteName = "app.tableray.tests.prefs.persist.\(UUID().uuidString)"
        guard let defaults = UserDefaults(suiteName: suiteName) else {
            XCTFail("Failed to create isolated UserDefaults suite")
            return
        }
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let debugEnv = ChannelEnvironment.defaults(for: .debug)
        let store = AppPreferencesStore(
            channelEnv: debugEnv,
            userDefaults: defaults,
            applySideEffects: false
        )
        store.appearanceMode = .dark
        store.menuBarVisibility = .never
        store.hideConnectionCenterOnWorkspaceOpen = true
        store.gridRowDensity = .comfortable
        store.gridFontSize = 14
        store.sqlDefaultFontSize = 16

        let reloaded = AppPreferencesStore(
            channelEnv: debugEnv,
            userDefaults: defaults,
            applySideEffects: false
        )
        XCTAssertEqual(reloaded.appearanceMode, .dark)
        XCTAssertEqual(reloaded.menuBarVisibility, .never)
        XCTAssertTrue(reloaded.hideConnectionCenterOnWorkspaceOpen)
        XCTAssertEqual(reloaded.gridRowDensity, .comfortable)
        XCTAssertEqual(reloaded.gridRowDensity.rowHeight, SemanticTokens.comfortableRowHeight)
        XCTAssertEqual(reloaded.gridFontSize, 14)
        XCTAssertEqual(reloaded.sqlDefaultFontSize, 16)

        reloaded.gridFontSize = 99
        reloaded.sqlDefaultFontSize = 4
        XCTAssertEqual(reloaded.gridFontSize, AppPreferenceDefaults.defaultGridFontSize)
        XCTAssertEqual(reloaded.sqlDefaultFontSize, AppPreferenceDefaults.defaultSqlFontSize)
    }

    func testUnifiedSqlSyntaxPaletteMatchesAcrossEditorAndPreview() {
        XCTAssertNotEqual(
            SemanticTokens.sqlSyntaxNSColor(for: .string),
            SemanticTokens.sqlSyntaxNSColor(for: .dollarString)
        )

        let sql = "SELECT 'abc', $$pg$$, 42 FROM \"orders\" -- note"
        let highlighted = RowChangeSqlPreviewFormatter.highlightedSql(sql, engineKind: .postgres)
        let nsAttr = NSAttributedString(highlighted)

        let selectRange = (sql as NSString).range(of: "SELECT")
        let stringRange = (sql as NSString).range(of: "'abc'")
        let dollarRange = (sql as NSString).range(of: "$$pg$$")
        let numberRange = (sql as NSString).range(of: "42")
        let identRange = (sql as NSString).range(of: "\"orders\"")
        let commentRange = (sql as NSString).range(of: "-- note")

        XCTAssertEqual(
            nsAttr.attribute(.foregroundColor, at: selectRange.location, effectiveRange: nil) as? NSColor,
            SemanticTokens.sqlSyntaxNSColor(for: .keyword)
        )
        XCTAssertEqual(
            nsAttr.attribute(.foregroundColor, at: stringRange.location, effectiveRange: nil) as? NSColor,
            SemanticTokens.sqlSyntaxNSColor(for: .string)
        )
        XCTAssertEqual(
            nsAttr.attribute(.foregroundColor, at: dollarRange.location, effectiveRange: nil) as? NSColor,
            SemanticTokens.sqlSyntaxNSColor(for: .dollarString)
        )
        XCTAssertEqual(
            nsAttr.attribute(.foregroundColor, at: numberRange.location, effectiveRange: nil) as? NSColor,
            SemanticTokens.sqlSyntaxNSColor(for: .number)
        )
        XCTAssertEqual(
            nsAttr.attribute(.foregroundColor, at: identRange.location, effectiveRange: nil) as? NSColor,
            SemanticTokens.sqlSyntaxNSColor(for: .identifier)
        )
        XCTAssertEqual(
            nsAttr.attribute(.foregroundColor, at: commentRange.location, effectiveRange: nil) as? NSColor,
            SemanticTokens.sqlSyntaxNSColor(for: .comment)
        )
    }

    func testSolidActionButtonsMeetWcagAAContrastAcrossAllAppearances() {
        let pairs = [
            ContrastTokenPair(
                name: "warning",
                background: SemanticTokens.solidWarningBackground,
                foreground: SemanticTokens.solidWarningForeground
            ),
            ContrastTokenPair(
                name: "success",
                background: SemanticTokens.solidSuccessBackground,
                foreground: SemanticTokens.solidSuccessForeground
            ),
            ContrastTokenPair(
                name: "danger",
                background: SemanticTokens.solidDangerBackground,
                foreground: SemanticTokens.solidDangerForeground
            ),
        ]
        let appearances: [NSAppearance.Name] = [
            .aqua,
            .darkAqua,
            .accessibilityHighContrastAqua,
            .accessibilityHighContrastDarkAqua,
        ]
        for appearanceName in appearances {
            guard let appearance = NSAppearance(named: appearanceName) else {
                XCTFail("Missing system appearance \(appearanceName.rawValue)")
                continue
            }
            for pair in pairs {
                var ratio: Double = 0
                appearance.performAsCurrentDrawingAppearance {
                    let resolvedBg = NSColor(pair.background).usingColorSpace(.sRGB)
                    let resolvedFg = NSColor(pair.foreground).usingColorSpace(.sRGB)
                    if let resolvedBg, let resolvedFg {
                        ratio = Self.wcagContrastRatio(resolvedFg, resolvedBg)
                    }
                }
                XCTAssertGreaterThanOrEqual(
                    ratio,
                    4.5,
                    "Solid \(pair.name) button must meet WCAG AA >= 4.5:1 in \(appearanceName.rawValue) (got \(ratio))"
                )
            }
        }
    }

    func testMenuBarModelIncludesSettingsWithZeroSensitiveLeakage() {
        let model = MenuBarVisibilityModel(preference: .always)
        let titles = model.menuItemTitles(workspaceWindowCount: 2)
        XCTAssertTrue(titles.contains("设置…"))
        XCTAssertTrue(titles.contains("显示连接中心"))
        for title in titles {
            XCTAssertFalse(title.contains("127.0.0.1"))
            XCTAssertFalse(title.contains("SELECT"))
            XCTAssertFalse(title.contains("3306"))
        }
    }

    func testAutoHideConnectionCenterRestoresFlagWhenLastWorkspaceCloses() throws {
        let suiteName = "app.tableray.tests.runtime.\(UUID().uuidString)"
        guard let defaults = UserDefaults(suiteName: suiteName) else {
            XCTFail("Failed to create UserDefaults suite")
            return
        }
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-prefs-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let env = ChannelEnvironment.defaults(for: .debug, applicationSupportBaseURL: tempDir)
        let runtime = AppRuntime(
            channelEnv: env,
            userDefaults: defaults,
            applyPreferenceSideEffects: false
        )
        runtime.preferences.hideConnectionCenterOnWorkspaceOpen = true

        var restoredHubCount = 0
        runtime.openConnectionCenterHandler = {
            restoredHubCount += 1
        }
        runtime.hidConnectionCenterAutomatically = true

        runtime.restoreConnectionCenterIfAutoHidden()
        XCTAssertEqual(restoredHubCount, 1)
        XCTAssertFalse(runtime.hidConnectionCenterAutomatically)
    }
}

extension AppearanceAndSettingsTests {
    func testObjectBrowserOutlineViewUsesUnifiedClearSurfaceWithoutSourceListVibrancy() throws {
        let outlineWrapper = ObjectBrowserOutlineView(
            rootNodes: [],
            filterText: "",
            onExpandNode: { _ in },
            onOpenObject: { _ in },
            onNewSqlForContext: { _, _ in },
            onRefreshNode: { _ in }
        )
        let host = NSHostingView(rootView: outlineWrapper.frame(width: 220, height: 300))
        host.frame = NSRect(x: 0, y: 0, width: 220, height: 300)
        host.layoutSubtreeIfNeeded()

        func findOutline(in view: NSView) -> NSOutlineView? {
            if let outline = view as? NSOutlineView { return outline }
            for subview in view.subviews {
                if let match = findOutline(in: subview) { return match }
            }
            return nil
        }

        let outline = try XCTUnwrap(findOutline(in: host))
        XCTAssertNotEqual(outline.style, .sourceList)
        XCTAssertEqual(outline.backgroundColor, .clear)
    }

    private static func wcagContrastRatio(_ lhs: NSColor, _ rhs: NSColor) -> Double {
        let lhsLum = relativeLuminance(lhs)
        let rhsLum = relativeLuminance(rhs)
        let lighter = max(lhsLum, rhsLum)
        let darker = min(lhsLum, rhsLum)
        return (lighter + 0.05) / (darker + 0.05)
    }

    private static func relativeLuminance(_ color: NSColor) -> Double {
        func linearize(_ channel: CGFloat) -> Double {
            let val = Double(channel)
            return val <= 0.03928 ? val / 12.92 : pow((val + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * linearize(color.redComponent)
            + 0.7152 * linearize(color.greenComponent)
            + 0.0722 * linearize(color.blueComponent)
    }
}
