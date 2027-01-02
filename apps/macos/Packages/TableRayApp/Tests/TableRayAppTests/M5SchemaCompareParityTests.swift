import CryptoKit
import Foundation
import Testing
@testable import TableRayApp

@Suite("M5-11: Golden snapshot byte-parity between Swift EngineClient and Rust acceptance")
struct M5SchemaCompareParityTests {
    /// SHA-256 of `renderedSqlDeterministic` produced by `./scripts/test-dbs.sh --m5` (ME1 version-decoupled header).
    private static let mysqlGoldenSha256 =
        "4bb7325bea0843ea45418f59b5c30f093151c1b0bbc45cc42d00d2ccf403a943"
    private static let postgresGoldenSha256 =
        "72693608cc3060c943a2f3071f57ca21fe656499acb64f0c222e0aab0de02bb7"

    @Test("MySQL 8.4 golden snapshots match Rust deterministic SQL SHA-256 and risk defaults")
    func mysqlGoldenParityMatchesRustAcceptance() throws {
        let engine = try makeEngine()
        let desiredJson = try loadFixture("mysql84_desired.json")
        let targetJson = try loadFixture("mysql84_target.json")
        let desired = try engine.loadSchemaSnapshotFromJson(desiredJson)
        let target = try engine.loadSchemaSnapshotFromJson(targetJson)
        #expect(desired.snapshotId == "snap_golden_mysql84_desired_v1")
        #expect(target.snapshotId == "snap_golden_mysql84_target_v1")

        let diff = try engine.diffSchemaSnapshots(
            desiredSnapshotJson: desired.snapshotJson,
            targetSnapshotJson: target.snapshotJson
        )
        try assertMysqlGoldenDiff(diff)

        let plan = try engine.prepareMigrationPlan(
            desiredSnapshotJson: desired.snapshotJson,
            targetSnapshotJson: target.snapshotJson,
            request: defaultOfflineRequest(from: diff)
        )
        #expect(plan.allowedAction == "export_only")
        #expect(!plan.persistedToLocalStore)
        #expect(plan.renderedSqlDeterministic.contains("ADD COLUMN `remark`"))
        #expect(!plan.renderedSqlDeterministic.contains("DROP COLUMN `legacy_code`"))
        #expect(!plan.unresolvedRenames.isEmpty)
        #expect(sha256Hex(plan.renderedSqlDeterministic) == Self.mysqlGoldenSha256)

        try assertDirectoryExport(engine: engine, plan: plan)
    }

    @Test("PostgreSQL 17 golden snapshots match Rust deterministic SQL SHA-256 and CONCURRENTLY")
    func postgresGoldenParityMatchesRustAcceptance() throws {
        let engine = try makeEngine()
        let desiredJson = try loadFixture("postgres17_desired.json")
        let targetJson = try loadFixture("postgres17_target.json")
        let desired = try engine.loadSchemaSnapshotFromJson(desiredJson)
        let target = try engine.loadSchemaSnapshotFromJson(targetJson)

        let diff = try engine.diffSchemaSnapshots(
            desiredSnapshotJson: desired.snapshotJson,
            targetSnapshotJson: target.snapshotJson
        )
        for columnName in ["id", "order_no", "created_at"] {
            #expect(!diff.allItems.contains { $0.objectName == columnName })
        }
        #expect(diff.allItems.contains { $0.objectName == "remark" && $0.defaultSelected })
        #expect(diff.allItems.contains { $0.objectName == "legacy_code" && !$0.defaultSelected })

        let plan = try engine.prepareMigrationPlan(
            desiredSnapshotJson: desired.snapshotJson,
            targetSnapshotJson: target.snapshotJson,
            request: defaultOfflineRequest(from: diff)
        )
        #expect(plan.renderedSqlDeterministic.contains(
            "ALTER TABLE \"public\".\"orders\" ADD COLUMN \"remark\""
        ))
        #expect(sha256Hex(plan.renderedSqlDeterministic) == Self.postgresGoldenSha256)

        let concurrent = AppMigrationPlanRequest(
            bindingMode: .offlineSnapshots,
            selectedItemIds: diff.allItems.filter(\.defaultSelected).map(\.diffItemId),
            renameDecisions: [],
            filterMetadataOnly: false,
            pgIndexConcurrently: true
        )
        let concurrentPlan = try engine.prepareMigrationPlan(
            desiredSnapshotJson: desired.snapshotJson,
            targetSnapshotJson: target.snapshotJson,
            request: concurrent
        )
        #expect(concurrentPlan.renderedSqlDeterministic.contains(
            "CREATE INDEX CONCURRENTLY \"idx_orders_created_at\""
        ))
    }

    @Test("Cross-dialect golden snapshots are rejected at the engine entry")
    func crossDialectGoldenSnapshotsAreRejected() throws {
        let engine = try makeEngine()
        let mysqlJson = try loadFixture("mysql84_desired.json")
        let postgresJson = try loadFixture("postgres17_target.json")
        #expect(throws: (any Error).self) {
            try engine.diffSchemaSnapshots(
                desiredSnapshotJson: mysqlJson,
                targetSnapshotJson: postgresJson
            )
        }
    }
}

private extension M5SchemaCompareParityTests {
    func makeEngine() throws -> EngineClient {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tr_m5_parity_\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return try EngineClient(dataDir: dir)
    }

    func loadFixture(_ fileName: String) throws -> String {
        let url = try snapshotsDirectory().appendingPathComponent(fileName)
        return try String(contentsOf: url, encoding: .utf8)
    }

    func snapshotsDirectory() throws -> URL {
        var cursor = URL(fileURLWithPath: #filePath)
        for _ in 0 ..< 10 {
            cursor.deleteLastPathComponent()
            let candidate = cursor.appendingPathComponent("fixtures/snapshots")
            let marker = candidate.appendingPathComponent("mysql84_desired.json")
            if FileManager.default.fileExists(atPath: marker.path) {
                return candidate
            }
        }
        throw ParityFixtureError.snapshotsDirectoryMissing
    }

    func defaultOfflineRequest(from diff: AppSchemaDiff) -> AppMigrationPlanRequest {
        AppMigrationPlanRequest(
            bindingMode: .offlineSnapshots,
            selectedItemIds: diff.allItems.filter(\.defaultSelected).map(\.diffItemId),
            renameDecisions: [],
            filterMetadataOnly: false,
            pgIndexConcurrently: false
        )
    }

    func assertMysqlGoldenDiff(_ diff: AppSchemaDiff) throws {
        #expect(!diff.allItems.contains { $0.objectName == "id" })
        let remark = try #require(diff.allItems.first { $0.objectName == "remark" })
        #expect(remark.defaultSelected)
        #expect(remark.riskLevel == .low)
        let legacy = try #require(diff.allItems.first { $0.objectName == "legacy_code" })
        #expect(!legacy.defaultSelected)
        #expect(legacy.riskLevel == .high)
        #expect(diff.renameCandidates.contains {
            $0.oldColumnName == "customer_phone" && $0.newColumnName == "buyer_phone"
        })
        #expect(diff.unsupportedOrUncovered.count >= 3)
    }

    func assertDirectoryExport(engine: EngineClient, plan: AppMigrationPlan) throws {
        let exportDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tr_m5_export_\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: exportDir) }
        let receipt = try engine.exportMigrationBundle(
            planJson: plan.planJson,
            outputPath: exportDir.path,
            bundleMode: .directoryBundle
        )
        #expect(receipt.writtenFiles.count == 3)
        for fileName in ["migration.sql", "prechecks.sql", "report.md"] {
            let path = exportDir.appendingPathComponent(fileName).path
            #expect(FileManager.default.fileExists(atPath: path))
        }
    }

    func sha256Hex(_ text: String) -> String {
        SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
    }
}

private enum ParityFixtureError: Error {
    case snapshotsDirectoryMissing
}
