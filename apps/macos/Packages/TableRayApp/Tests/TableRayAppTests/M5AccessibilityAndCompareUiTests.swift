import AppKit
import Foundation
import SwiftUI
import Testing
@testable import TableRayApp

@Suite("M5-09: Accessibility, Reduce Motion, High-Contrast Diff Tints & SchemaCompare State Machine")
struct M5AccessibilityAndCompareUiTests {
    @Test("VoiceOver cell descriptions distinguish NULL, empty string, unloaded, and draft badges")
    func gridCellAccessibilityDescriptions() {
        let nullText = AccessibilityHelpers.gridCellDescription(
            columnName: "remark",
            value: .null,
            draftBadge: nil
        )
        #expect(nullText.contains("remark"))
        #expect(nullText.contains("NULL"))

        let emptyText = AccessibilityHelpers.gridCellDescription(
            columnName: "note",
            value: .text(""),
            draftBadge: .modified
        )
        #expect(emptyText.contains("空字符串"))
        #expect(emptyText.contains("已修改未提交"))

        let unloadedText = AccessibilityHelpers.gridCellDescription(
            columnName: "payload",
            value: .unloaded(byteLen: 8_388_608, preview: "{\"a\":1}"),
            draftBadge: nil
        )
        #expect(unloadedText.contains("已省略长内容"))
        #expect(unloadedText.contains("8388608"))
    }

    @Test("VoiceOver SchemaCompare direction, diff row, and menu bar labels contain zero secrets")
    func schemaCompareAndMenuBarAccessibilityLabels() {
        let dir = AccessibilityHelpers.schemaCompareDirectionDescription(
            desiredName: "MySQL 开发库",
            targetName: "MySQL 测试库"
        )
        #expect(dir == "期望结构 MySQL 开发库 到 准备修改 MySQL 测试库")

        let row = AccessibilityHelpers.schemaCompareDiffRowDescription(
            tableName: "orders",
            category: .deletion,
            summary: "删除列 legacy_code",
            riskLevel: .high,
            isSelected: false
        )
        #expect(row.contains("orders"))
        #expect(row.contains("删除"))
        #expect(row.contains("高风险"))
        #expect(row.contains("未勾选"))

        for state in MenuBarStatusState.allCases {
            let label = AccessibilityHelpers.menuBarStatusDescription(for: state)
            #expect(label.contains("TableRay"))
            #expect(!label.contains("127.0.0.1"))
            #expect(!label.contains("SELECT"))
            #expect(!label.contains("password"))
        }
    }

    @Test("AppMotion collapses animations to nil when Reduce Motion is enabled")
    @MainActor
    func reduceMotionCollapsesAnimation() {
        #expect(AppMotion.animation(reduceMotionOverride: true) == nil)
        #expect(AppMotion.animation(reduceMotionOverride: false) != nil)
    }

    @Test("M5 diff surface tokens step up alpha monotonically across Light < Dark < High Contrast")
    @MainActor
    func diffTokensRespectAppearanceTintCurves() throws {
        let tokens = [
            SemanticTokens.diffAddedNSColor,
            SemanticTokens.diffModifiedNSColor,
            SemanticTokens.diffRemovedNSColor,
            SemanticTokens.diffRenameNSColor,
            SemanticTokens.diffUncoveredNSColor,
        ]
        let light = try #require(NSAppearance(named: .aqua))
        let dark = try #require(NSAppearance(named: .darkAqua))

        for token in tokens {
            let alphaLight = resolvedAlpha(token, appearance: light)
            let alphaDark = resolvedAlpha(token, appearance: dark)
            #expect(alphaDark > alphaLight)
            #expect(alphaLight >= 0.08 && alphaLight <= 0.14)
            #expect(alphaDark >= 0.14 && alphaDark <= 0.22)
        }

        // Verify 4-cell high-contrast resolution curve (Light < HC-Light and Dark < HC-Dark).
        let curve = SemanticTokens.AppearanceTierValues<CGFloat>(
            light: 0.10, dark: 0.16, highContrastLight: 0.22, highContrastDark: 0.26
        )
        let alphaLight = SemanticTokens.resolvedAppearanceValue(
            for: light, values: curve, increaseContrastOverride: false
        )
        let alphaHcLight = SemanticTokens.resolvedAppearanceValue(
            for: light, values: curve, increaseContrastOverride: true
        )
        let alphaDark = SemanticTokens.resolvedAppearanceValue(
            for: dark, values: curve, increaseContrastOverride: false
        )
        let alphaHcDark = SemanticTokens.resolvedAppearanceValue(
            for: dark, values: curve, increaseContrastOverride: true
        )
        #expect(alphaHcLight > alphaLight)
        #expect(alphaHcDark > alphaDark)
        #expect(alphaHcDark > alphaHcLight)
    }

    @Test("CommandRegistry exposes schemaCompare as non-mutating Cmd+Shift+D command")
    func commandRegistryIncludesSchemaCompare() {
        let desc = CommandRegistry.resolve(.schemaCompare, context: CommandFocusContext())
        #expect(desc.shortcutDisplay == "⌘⇧D")
        #expect(desc.isEnabled)
        #expect(!desc.mutatesDatabase)
    }

    @Test("SchemaCompareViewModel reverse clears selections, hideMetadata deselects without re-check")
    @MainActor
    func schemaCompareViewModelSafetyStateMachine() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tr_m5_ui_\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        let engine = try EngineClient(dataDir: dir)
        let viewModel = SchemaCompareViewModel(engine: engine, keychain: InMemoryKeychainStore())

        let (desiredJson, targetJson) = Self.makeSyntheticMySqlSnapshotPair()
        try viewModel.loadOfflineSnapshots(desiredJson: desiredJson, targetJson: targetJson)

        let diff = try #require(viewModel.diff)
        #expect(viewModel.selectedItemIds.contains("tbl::orders::add_col::remark"))
        #expect(!viewModel.selectedItemIds.contains("tbl::orders::drop_col::legacy_flag"))

        // Rename candidate starts unresolved & not selected; adjudicating it populates rename step.
        let candidate = try #require(diff.renameCandidates.first)
        #expect(viewModel.renameDecisions[candidate.candidateId] == .unresolved)
        viewModel.setRenameDecision(candidate: candidate, decision: .renameColumn)
        #expect(viewModel.selectedItemIds.contains(candidate.renameDiffItemId))

        // Hiding metadata-only items deselects them immediately; un-hiding must NOT silently re-select.
        let metaItem = try #require(diff.allItems.first(where: { $0.isMetadataOnly }))
        if !viewModel.selectedItemIds.contains(metaItem.diffItemId) {
            viewModel.toggleDiffItemSelection(metaItem.diffItemId)
        }
        viewModel.setHideMetadataOnly(true)
        #expect(!viewModel.selectedItemIds.contains(metaItem.diffItemId))
        viewModel.setHideMetadataOnly(false)
        #expect(!viewModel.selectedItemIds.contains(metaItem.diffItemId))

        // Table-level checkbox never auto-selects deletions.
        viewModel.toggleTableLowRiskItems(tableKey: "orders")
        #expect(!viewModel.selectedItemIds.contains("tbl::orders::drop_col::legacy_flag"))

        // Reversing direction MUST clear all selections & rename decisions and show warning banner.
        viewModel.reverseDirection()
        #expect(viewModel.selectedItemIds.isEmpty)
        #expect(viewModel.renameDecisions.isEmpty)
        #expect(viewModel.statusBanner?.isWarning == true)
    }

    @Test("Remediation: selectionStats matches plan after separateDropAndAdd, and endpoint switches clear stale DB")
    @MainActor
    func remediationSelectionStatsAndEndpointSelectionGuards() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tr_m5_remed_\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        let engine = try EngineClient(dataDir: dir)
        let viewModel = SchemaCompareViewModel(engine: engine, keychain: InMemoryKeychainStore())

        let (desiredJson, targetJson) = Self.makeSyntheticMySqlSnapshotPair()
        try viewModel.loadOfflineSnapshots(desiredJson: desiredJson, targetJson: targetJson)

        let diff = try #require(viewModel.diff)
        let candidate = try #require(diff.renameCandidates.first)
        viewModel.setRenameDecision(candidate: candidate, decision: .separateDropAndAdd)
        let plan = try #require(viewModel.plan)

        // selectionStats.unhandledOrUncovered must agree with Rust plan unhandled totals (no double-subtraction).
        let expectedUnhandled = plan.unselectedItems.count
            + plan.unresolvedRenames.count
            + plan.uncoveredItems.count
            + plan.permissionGaps.count
        #expect(viewModel.selectionStats.unhandledOrUncovered == expectedUnhandled)

        // PrechecksOnly atomic export goes through Rust engine and creates a readable SQL file.
        let precheckFile = dir.appendingPathComponent("only-prechecks.sql")
        let receipt = try engine.exportMigrationBundle(
            planJson: plan.planJson,
            outputPath: precheckFile.path,
            bundleMode: .prechecksOnly
        )
        #expect(receipt.bundleMode == .prechecksOnly)
        #expect(FileManager.default.fileExists(atPath: precheckFile.path))

        // Switching to a profile without a default database MUST clear the previous database name.
        var draftA = AppProfileDraft(name: "Conn A", host: "127.0.0.1", port: 13306, username: "u")
        draftA.defaultDatabase = "shop_dev"
        var draftB = AppProfileDraft(name: "Conn B", host: "127.0.0.1", port: 13306, username: "u")
        draftB.defaultDatabase = ""
        let profA = try engine.saveProfile(draftA).profile
        let profB = try engine.saveProfile(draftB).profile
        viewModel.reloadProfiles()
        viewModel.selectEndpointConnection(isTarget: false, connectionId: profA.connectionId)
        #expect(viewModel.desiredDatabase == "shop_dev")
        viewModel.selectEndpointConnection(isTarget: false, connectionId: profB.connectionId)
        #expect(viewModel.desiredDatabase.isEmpty)

        // Same endpoint pair guard detects identical (connection, db).
        viewModel.desiredConnectionId = profA.connectionId
        viewModel.targetConnectionId = profA.connectionId
        viewModel.desiredDatabase = "shop_dev"
        viewModel.targetDatabase = "shop_dev"
        #expect(viewModel.isSameEndpointPair)
    }

    private func resolvedAlpha(_ color: NSColor, appearance: NSAppearance) -> CGFloat {
        var alpha: CGFloat = 0
        appearance.performAsCurrentDrawingAppearance {
            alpha = color.usingColorSpace(.sRGB)?.alphaComponent ?? 0
        }
        return alpha
    }
}

private extension M5AccessibilityAndCompareUiTests {
    static func makeSyntheticMySqlSnapshotPair() -> (String, String) {
        let desiredCols = """
        [
          \(makeMySqlColJson(ord: 1, name: "id", type: "bigint", nullable: false, isPk: true, extra: "auto_increment")),
          \(makeMySqlColJson(ord: 2, name: "remark", type: "varchar(255)", nullable: true)),
          \(makeMySqlColJson(ord: 3, name: "display_name", type: "varchar(128)", nullable: true))
        ]
        """
        let targetCols = """
        [
          \(makeMySqlColJson(ord: 1, name: "id", type: "bigint", nullable: false, isPk: true, extra: "auto_increment")),
          \(makeMySqlColJson(ord: 2, name: "legacy_flag", type: "datetime", nullable: true)),
          \(makeMySqlColJson(ord: 3, name: "old_name", type: "varchar(64)", nullable: true))
        ]
        """
        let desired = makeMySqlSnapshotJson(
            id: "snap_ui_desired",
            connId: "conn_dev",
            dbName: "dev_shop",
            connName: "开发 MySQL",
            envName: "开发",
            token: "Blue",
            colsJson: desiredCols,
            tableComment: "订单主表-新版"
        )
        let target = makeMySqlSnapshotJson(
            id: "snap_ui_target",
            connId: "conn_test",
            dbName: "test_shop",
            connName: "测试 MySQL",
            envName: "测试",
            token: "Teal",
            colsJson: targetCols,
            tableComment: "订单主表-旧版"
        )
        return (desired, target)
    }

    static func makeMySqlColJson(
        ord: Int,
        name: String,
        type: String,
        nullable: Bool,
        isPk: Bool = false,
        extra: String = ""
    ) -> String {
        let defKind = nullable ? "Null" : "None"
        let autoInc = extra == "auto_increment" ? "true" : "false"
        return """
        {
          "ordinal": \(ord), "name": "\(name)", "data_type": "\(type)",
          "nullable": \(nullable), "default_value": "\(defKind)",
          "is_primary_key": \(isPk), "comment": null,
          "dialect_meta": {
            "MySql": {
              "charset": null, "collation": null, "auto_increment": \(autoInc),
              "on_update_expression": null, "generation_expression": null,
              "generation_kind": null, "extra_raw": "\(extra)"
            }
          }
        }
        """
    }

    // swiftlint:disable:next function_parameter_count
    static func makeMySqlSnapshotJson(
        id: String,
        connId: String,
        dbName: String,
        connName: String,
        envName: String,
        token: String,
        colsJson: String,
        tableComment: String
    ) -> String {
        """
        {
          "schema_v": 1,
          "snapshot_id": "\(id)",
          "endpoint": {
            "connection_id": "\(connId)", "config_revision": 1, "account_context": "u",
            "dialect": "MySql84", "dialect_version": "8.4.4", "database": "\(dbName)", "schema": null
          },
          "display": {
            "connection_name": "\(connName)",
            "environment_tag": { "name": "\(envName)", "symbol_name": "circle.fill", "color_token": "\(token)" },
            "safety_profile": "Standard"
          },
          "scope": "WholeDatabase",
          "snapshot_revision": 1,
          "schema_digest": "digest_\(id)",
          "captured_at": "2027-01-01T00:00:00Z",
          "tables": [{
            "identity": {
              "connection_id": "\(connId)", "config_revision": 1, "account_context": "u",
              "database": "\(dbName)", "schema": null,
              "object_type": "Table", "object_name": "orders"
            },
            "dialect": "MySql84", "dialect_version": "8.4.4",
            "snapshot_revision": 1, "schema_digest": "tdigest_\(id)",
            "captured_at": "2027-01-01T00:00:00Z",
            "comment": "\(tableComment)",
            "columns": \(colsJson),
            "indexes": [{
              "name": "PRIMARY", "kind": "Primary", "method": "BTREE",
              "key_parts": [{
                "ordinal": 1, "column_name": "id", "expression": null,
                "direction": "Asc", "prefix_length": null, "nulls_order": null
              }],
              "include_columns": [], "comment": null,
              "dialect_meta": { "MySql": { "is_visible": true } }
            }],
            "foreign_keys": [], "check_constraints": [], "triggers": [],
            "table_meta": {
              "MySql": {
                "engine": "InnoDB", "charset": "utf8mb4", "collation": "utf8mb4_0900_ai_ci",
                "row_format": "Dynamic", "auto_increment": null, "is_partitioned": false
              }
            },
            "raw_ddl": "", "uncovered_items": []
          }],
          "uncovered_items": [],
          "permission_gaps": []
        }
        """
    }
}

private final class InMemoryKeychainStore: KeychainStoring, @unchecked Sendable {
    let serviceName = "app.tableray.tests.m5"
    private var storage: [String: String] = [:]

    func saveSecret(_ secret: String, forAccount account: String) throws {
        storage[account] = secret
    }

    func loadSecret(forAccount account: String) throws -> String? {
        storage[account]
    }

    func deleteSecret(forAccount account: String) throws {
        storage.removeValue(forKey: account)
    }
}
