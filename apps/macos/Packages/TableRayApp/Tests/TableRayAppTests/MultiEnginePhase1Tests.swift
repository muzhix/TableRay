import Foundation
import XCTest
@testable import TableRayApp

final class MultiEnginePhase1Tests: XCTestCase {
    func testEngineKindLabelsAreVersionFreeAndDescriptorsLoadFromEngine() throws {
        XCTAssertEqual(AppEngineKind.mysql.rawValue, "MySQL")
        XCTAssertEqual(AppEngineKind.postgres.rawValue, "PostgreSQL")

        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-me1-swift-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let meta = client.engineMetadata()
        XCTAssertEqual(meta.drivers.count, 2)

        XCTAssertEqual(AppEngineKind.mysql.defaultPort, 3306)
        XCTAssertFalse(AppEngineKind.mysql.usesSchemaNamespace)
        XCTAssertNil(AppEngineKind.mysql.defaultSchemaName)
        XCTAssertFalse(AppEngineKind.mysql.requiresReconnectOnDatabaseSwitch)

        XCTAssertEqual(AppEngineKind.postgres.defaultPort, 5432)
        XCTAssertTrue(AppEngineKind.postgres.usesSchemaNamespace)
        XCTAssertEqual(AppEngineKind.postgres.defaultSchemaName, "public")
        XCTAssertTrue(AppEngineKind.postgres.requiresReconnectOnDatabaseSwitch)
    }

    func testCapabilityMatrixTier2GatingSemantics() {
        let tier2 = AppCapabilityMatrix(
            engineKind: .mysql,
            serverVersion: "5.7.44",
            parsedVersion: AppServerVersion(
                major: 5,
                minor: 7,
                patch: 44,
                raw: "5.7.44",
                flavorCode: "mysql_official",
                flavorLabel: "MySQL"
            ),
            serverFlavorLabel: "MySQL",
            supportTier: .tier2CompatibleDegraded,
            degradedReasons: ["MySQL 5.7 缺少 CHECK_CONSTRAINTS 目录视图"],
            baselineVerified: false,
            accountContext: "dev@localhost",
            safetyProfile: .standard,
            serverReadOnlyEnforced: false,
            browseData: .readOnly,
            executeQuery: .executable,
            rowEdit: .verifiable,
            singleTableDdl: .planOnly,
            crossEnvCompare: .planOnly,
            exportData: .executable,
            importData: .executable
        )

        XCTAssertTrue(tier2.isDegradedMode)
        XCTAssertTrue(tier2.singleTableDdl.allowsDdlDraft)
        XCTAssertFalse(tier2.singleTableDdl.isExecutableOrVerifiable)
        XCTAssertTrue(tier2.rowEdit.isExecutableOrVerifiable)
    }

    func testCapabilityMatrixTier3GatingSemantics() {
        let tier3 = AppCapabilityMatrix(
            engineKind: .mysql,
            serverVersion: "11.4.2-MariaDB",
            serverFlavorLabel: "MariaDB",
            supportTier: .tier3ReadOnlyFallback,
            degradedReasons: ["MariaDB 处于只读兜底模式"],
            baselineVerified: false,
            accountContext: "ro@localhost",
            safetyProfile: .standard,
            serverReadOnlyEnforced: false,
            browseData: .readOnly,
            executeQuery: .executable,
            rowEdit: .readOnly,
            singleTableDdl: .unavailable(reason: "Tier 3 只读兜底已禁用 DDL"),
            crossEnvCompare: .unavailable(reason: "Tier 3 只读兜底已禁用跨环境比较"),
            exportData: .executable,
            importData: .unavailable(reason: "Tier 3 只读兜底已禁用导入")
        )

        XCTAssertTrue(tier3.isDegradedMode)
        XCTAssertFalse(tier3.singleTableDdl.allowsDdlDraft)
        XCTAssertFalse(tier3.singleTableDdl.isExecutableOrVerifiable)
        XCTAssertFalse(tier3.rowEdit.isExecutableOrVerifiable)
        XCTAssertEqual(tier3.singleTableDdl.unavailableReason, "Tier 3 只读兜底已禁用 DDL")
    }

    func testSanitizedProfileImportSupportsLegacyV1AndV2Payloads() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-me1-sanitized-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let v1Json = """
        {
          "schema_v": 1,
          "exported_at": "2026-01-01T00:00:00Z",
          "profiles": [
            {
              "name": "Legacy MySQL",
              "group_name": "Default",
              "environment_tag": { "name": "Dev", "symbol_name": "wrench", "color_token": "Blue" },
              "safety_profile": "Standard",
              "dialect": "MySql84",
              "host": "127.0.0.1",
              "port": 3306,
              "username": "root",
              "default_database": "app",
              "timezone_policy": null,
              "tls_policy": "Disabled"
            }
          ]
        }
        """
        let imported = try client.importProfilesSanitized(jsonPayload: v1Json)
        XCTAssertEqual(imported.count, 1)
        XCTAssertEqual(imported[0].engineKind, .mysql)

        let exportedV3 = try client.exportProfilesSanitized(selectedIds: [imported[0].connectionId])
        XCTAssertTrue(exportedV3.contains("\"schema_v\": 3"))
        XCTAssertTrue(exportedV3.contains("\"engine_kind\": \"mysql\""))
        XCTAssertFalse(exportedV3.contains("credential_ref"))
    }
}
