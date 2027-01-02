import Foundation
import XCTest
@testable import TableRayApp

/// ME2-02 automated unit tests for the two-step New Connection Engine Picker,
/// polymorphic `AppConnectionEndpoint`, URI import bridge, and smart engine-switch preservation.
final class MultiEnginePhase2Tests: XCTestCase {
    func testEngineCatalogSearchMatchesAliasesAcrossAllTenEngines() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-me2-catalog-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let client = try EngineClient(dataDir: dir)
        let catalog = client.listEngineCatalog()
        XCTAssertEqual(catalog.count, 10)

        let pgMatches = catalog.filter { $0.matchesSearch("pg") }
        XCTAssertTrue(pgMatches.contains { $0.engineKind == .postgres })

        let sqliteMatches = catalog.filter { $0.matchesSearch("lite") }
        XCTAssertTrue(sqliteMatches.contains { $0.engineKind == .sqlite })

        let mssqlMatches = catalog.filter { $0.matchesSearch("tds") }
        XCTAssertTrue(mssqlMatches.contains { $0.engineKind == .mssql })

        let chMatches = catalog.filter { $0.matchesSearch("ch") }
        XCTAssertTrue(chMatches.contains { $0.engineKind == .clickhouse })
    }

    func testParseConnectionUriBridgeSupportsTcpLocalFileAndCloudHttp() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-me2-uri-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let client = try EngineClient(dataDir: dir)

        let pgParsed = try client.parseConnectionUri("postgresql://alice:s3cr3t@127.0.0.1:5433/orders")
        XCTAssertEqual(pgParsed.engineKind, .postgres)
        XCTAssertEqual(pgParsed.defaultDatabase, "orders")
        XCTAssertEqual(pgParsed.password, "s3cr3t")
        if case let .tcp(host, port, user, _, _, _) = pgParsed.endpoint {
            XCTAssertEqual(host, "127.0.0.1")
            XCTAssertEqual(port, 5433)
            XCTAssertEqual(user, "alice")
        } else {
            XCTFail("Expected TCP endpoint for postgres URI")
        }

        let sqlite = try client.parseConnectionUri("sqlite:///tmp/demo/sample.sqlite?mode=ro")
        XCTAssertEqual(sqlite.engineKind, .sqlite)
        if case let .localFile(path, readOnly, _, _, _) = sqlite.endpoint {
            XCTAssertEqual(path, "/tmp/demo/sample.sqlite")
            XCTAssertTrue(readOnly)
        } else {
            XCTFail("Expected LocalFile endpoint for sqlite URI")
        }

        let clickhouseParsed = try client.parseConnectionUri("clickhouses://analyst:tok@ch.internal:8443/logs")
        XCTAssertEqual(clickhouseParsed.engineKind, .clickhouse)
        XCTAssertEqual(clickhouseParsed.endpoint.kind, .cloudHttp)
        XCTAssertEqual(clickhouseParsed.defaultDatabase, "logs")
    }

    func testSmartEngineSwitchPreservesGeneralFieldsAndSwapsDefaultPort() {
        let initial = AppProfileDraft(
            name: "核心业务库",
            groupName: "核心组",
            environmentTag: .staging,
            safetyProfile: .protected,
            engineKind: .mysql,
            host: "10.0.0.8",
            port: 3306,
            username: "dba_ro",
            defaultDatabase: "orders",
            timezonePolicy: "UTC",
            tlsPolicy: .verifyFull(customCaPem: nil),
            sshPolicy: .none,
            credentialRef: nil
        )

        // Switching TCP -> TCP keeps host/user/TLS and updates default port 3306 -> 5432.
        let switchedToPg = ConnectionFormHelper.applyEngineSelection(
            .postgres,
            to: initial,
            preserveGeneralFields: true
        )
        XCTAssertEqual(switchedToPg.engineKind, .postgres)
        XCTAssertEqual(switchedToPg.name, "核心业务库")
        XCTAssertEqual(switchedToPg.groupName, "核心组")
        XCTAssertEqual(switchedToPg.safetyProfile, .protected)
        XCTAssertEqual(switchedToPg.host, "10.0.0.8")
        XCTAssertEqual(switchedToPg.port, 5432)
        XCTAssertEqual(switchedToPg.username, "dba_ro")

        // Switching TCP -> LocalFile preserves general identity/safety while resetting endpoint to LocalFile.
        let switchedToSqlite = ConnectionFormHelper.applyEngineSelection(
            .sqlite,
            to: switchedToPg,
            preserveGeneralFields: true
        )
        XCTAssertEqual(switchedToSqlite.engineKind, .sqlite)
        XCTAssertEqual(switchedToSqlite.endpoint.kind, .localFile)
        XCTAssertEqual(switchedToSqlite.name, "核心业务库")
        XCTAssertEqual(switchedToSqlite.safetyProfile, .protected)
        XCTAssertNil(switchedToSqlite.defaultDatabase)
    }

    func testFrequentEnginesRanksEnabledEnginesFromSavedProfiles() {
        let catalog = AppEngineKind.allCases.map { kind in
            AppEngineCatalogEntry(
                engineKind: kind,
                displayName: kind.rawValue,
                shortLabel: kind.shortLabel,
                category: .relational,
                supportedEndpoints: [.tcp],
                defaultEndpoint: .tcp,
                defaultPort: 3306,
                usesSchemaNamespace: false,
                defaultSchemaName: nil,
                requiresReconnectOnDatabaseSwitch: false,
                supportsTimezonePolicy: true,
                isAnalyticalReadOnlyFirst: false,
                targetServerBaseline: "",
                capabilitySummary: "",
                searchAliases: [],
                uriSchemes: [],
                isCompiledEnabled: kind == .mysql || kind == .postgres,
                unavailableHint: nil
            )
        }
        let profiles = [
            makeSampleProfile(id: "c1", kind: .postgres),
            makeSampleProfile(id: "c2", kind: .postgres),
            makeSampleProfile(id: "c3", kind: .mysql),
            makeSampleProfile(id: "c4", kind: .sqlite),
        ]

        let frequent = ConnectionFormHelper.frequentEngines(from: profiles, catalog: catalog)
        XCTAssertEqual(frequent, [.postgres, .mysql])
    }

    func testPolymorphicLocalFileProfileRoundTripThroughEngineClient() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-me2-profile-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let client = try EngineClient(dataDir: dir)
        let saved = try client.saveProfile(
            AppProfileDraft(
                name: "本地样本 SQLite",
                groupName: "本地",
                environmentTag: .dev,
                safetyProfile: .standard,
                engineKind: .sqlite,
                endpoint: .localFile(
                    filePath: "/tmp/tableray/fixture.sqlite",
                    openReadOnly: true,
                    createIfMissing: false,
                    enableForeignKeys: true,
                    busyTimeoutMs: 5000
                )
            )
        )
        XCTAssertEqual(saved.profile.engineKind, .sqlite)
        XCTAssertEqual(saved.profile.endpoint.kind, .localFile)
        XCTAssertEqual(saved.profile.endpointSummary, "…/tableray/fixture.sqlite · 只读")
        XCTAssertTrue(saved.profile.accountContext.hasPrefix("local_file:"))

        let listed = try client.listProfiles()
        XCTAssertEqual(listed.count, 1)
        XCTAssertEqual(listed[0].endpoint, saved.profile.endpoint)
    }

    private func makeSampleProfile(id: String, kind: AppEngineKind) -> AppConnectionProfile {
        AppConnectionProfile(
            connectionId: id,
            name: id,
            groupName: "默认分组",
            environmentTag: .dev,
            safetyProfile: .standard,
            engineKind: kind,
            endpoint: .defaultEndpoint(for: kind),
            defaultDatabase: nil,
            timezonePolicy: nil,
            configRevision: 1,
            updatedAt: "2027-01-02T00:00:00Z"
        )
    }
}
