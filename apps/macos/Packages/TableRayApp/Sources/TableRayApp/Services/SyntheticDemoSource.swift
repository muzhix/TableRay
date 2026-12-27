import Foundation

/// Offline synthetic dual-environment data source for `D01` (explicitly marked as demo data).
public final class SyntheticDemoSource: GridSessionSource, @unchecked Sendable {
    public let isDemoSource = true
    private let fullEightMiBJson: String
    private let fullDevJson: String

    public init() {
        let baseHeader = [
            "{",
            "  \"env\": \"test\",",
            "  \"order_no\": \"TEST-2026-0001\",",
            "  \"note\": \"测试环境超长中文JSON样本\",",
            "  \"payload\": \"",
        ].joined(separator: "\n")
        let targetLen = 8 * 1024 * 1024
        let padCount = max(1024, targetLen - baseHeader.utf8.count - 3)
        fullEightMiBJson = baseHeader + String(repeating: "J", count: padCount) + "\"\n}"
        fullDevJson = [
            "{",
            "  \"env\": \"dev\",",
            "  \"order_no\": \"DEV-2026-0001\",",
            "  \"note\": \"开发环境样本\",",
            "  \"items\": [{\"sku\": \"DEV-1\", \"amount\": \"1288.500000\"}]",
            "}",
        ].joined(separator: "\n")
    }

    public func catalogEntries() async -> [WorkspaceObjectEntry] {
        Self.defaultCatalogEntries()
    }

    public static func defaultCatalogEntries() -> [WorkspaceObjectEntry] {
        PrototypeCatalogs.demoEntries()
    }

    public func loadTable(
        entry: WorkspaceObjectEntry,
        simulatedOverride: GridDisplayState?
    ) async throws -> GridLoadResult {
        let startTime = ContinuousClock.now
        if let overrideState = simulatedOverride {
            return makeSimulatedResult(entry: entry, state: overrideState)
        }
        if entry.identity.objectName == "wide_200_cols" {
            return buildWide200Result(startTime: startTime)
        }
        return buildOrdersResult(entry: entry, startTime: startTime)
    }

    public func fetchFullValue(
        entry: WorkspaceObjectEntry,
        row: AppTypedRow,
        column: AppColumnMeta
    ) async throws -> AppTypedValue {
        let colIndex = Int(column.ordinal)
        guard colIndex < row.values.count else { return .null }
        let current = row.values[colIndex]
        guard current.isUnloaded else { return current }
        return entry.environmentTag.tone == .test ? .text(fullEightMiBJson) : .text(fullDevJson)
    }

    public func cancelActiveRun() async {}

    public func closeAllSessions() async {}

    private func buildOrdersResult(
        entry: WorkspaceObjectEntry,
        startTime: ContinuousClock.Instant
    ) -> GridLoadResult {
        let isTest = entry.environmentTag.tone == .test
        let prefix = entry.identity.schema.map { "[\($0)] " } ?? ""
        let previewLen = UInt64(isTest ? fullEightMiBJson.utf8.count : fullDevJson.utf8.count)
        let preview = isTest
            ? "{\"env\":\"test\",\"order_no\":\"TEST-2026-0001\",\"note\":\"测试环境超长中文JSON样本\"…}"
            : "{\"env\":\"dev\",\"order_no\":\"DEV-2026-0001\"…}"
        let rows = [
            AppTypedRow(values: [
                .uint64(18_446_744_073_709_551_615),
                .text(isTest ? "\(prefix)TEST-2026-0001" : "DEV-2026-0001"),
                .decimal(raw: isTest ? "4520.000100" : "1288.500000", scale: 6),
                .text(isTest ? "paid" : "pending"),
                .text(isTest ? "测试环境同名订单 · 禁止误选" : "开发环境订单样本"),
                .unloaded(byteLen: previewLen, preview: preview),
                .temporal(raw: "2026-12-26 10:00:00.123456", precision: 6, tzContext: "UTC"),
            ]),
            AppTypedRow(values: [
                .uint64(9_007_199_254_740_993),
                .text(isTest ? "\(prefix)TEST-2026-0002" : "DEV-2026-0002"),
                .decimal(raw: "0.000000", scale: 6),
                .text("pending"),
                .emptyString,
                .null,
                .temporal(raw: "2026-12-26 10:15:00.000000", precision: 6, tzContext: "UTC"),
            ]),
            AppTypedRow(values: [
                .uint64(1003),
                .text(isTest ? "\(prefix)TEST-2026-0003" : "DEV-2026-0003"),
                .decimal(raw: "999999999999.999999", scale: 6),
                .text("cancelled"),
                .null,
                .text("{\"env\":\"\(entry.environmentTag.tone.rawValue)\",\"short\":true}"),
                .temporal(raw: "2026-12-26 10:20:00.999999", precision: 6, tzContext: "UTC"),
            ]),
        ]
        return GridLoadResult(
            columns: Self.orderColumns(),
            rows: rows,
            runState: .completed,
            displayState: .normal,
            firstBatchLatencyMs: elapsedMs(since: startTime),
            sessionTz: "UTC"
        )
    }

    private func makeSimulatedResult(
        entry: WorkspaceObjectEntry,
        state: GridDisplayState
    ) -> GridLoadResult {
        switch state {
        case .empty:
            GridLoadResult(
                columns: Self.orderColumns(),
                rows: [],
                runState: .completed,
                displayState: .empty,
                firstBatchLatencyMs: 0.5,
                sessionTz: "UTC"
            )
        case .permissionDenied:
            GridLoadResult(
                columns: [],
                rows: [],
                runState: .failed,
                displayState: .permissionDenied(detail: "当前账号无权查看该对象（\(entry.disambiguatedTitle)）"),
                firstBatchLatencyMs: 0.4,
                sessionTz: "UTC"
            )
        case .disconnected:
            GridLoadResult(
                columns: [],
                rows: [],
                runState: .unknownAfterDisconnect,
                displayState: .disconnected(detail: "连接已断开（点击手动重连）"),
                firstBatchLatencyMs: 0.3,
                sessionTz: "UTC"
            )
        case .truncated:
            GridLoadResult(
                columns: Self.orderColumns(),
                rows: [truncatedSampleRow()],
                runState: .truncated,
                displayState: .truncated(rowsRead: 10000),
                firstBatchLatencyMs: 1.2,
                sessionTz: "UTC"
            )
        case .normal, .loadingRetainingPrevious:
            GridLoadResult(
                columns: Self.orderColumns(),
                rows: [],
                runState: .running,
                displayState: .loadingRetainingPrevious,
                firstBatchLatencyMs: 0.5,
                sessionTz: "UTC"
            )
        }
    }

    private func truncatedSampleRow() -> AppTypedRow {
        AppTypedRow(values: [
            .int64(1),
            .text("TRUNC-0001"),
            .decimal(raw: "100.000000", scale: 6),
            .text("paid"),
            .text("截断预览样本"),
            .null,
            .temporal(raw: "2026-12-26 12:00:00.000000", precision: 6, tzContext: "UTC"),
        ])
    }

    private func buildWide200Result(startTime: ContinuousClock.Instant) -> GridLoadResult {
        let columns: [AppColumnMeta] = (0 ..< 200).map { idx in
            let name = idx == 0 ? "id" : String(format: "col_%03d", idx)
            let isLarge = idx == 5 || idx == 50 || idx == 150
            return AppColumnMeta(
                ordinal: UInt32(idx),
                name: name,
                dialectType: isLarge ? "MEDIUMTEXT" : (idx == 0 ? "BIGINT" : "VARCHAR(64)"),
                nullable: idx != 0
            )
        }
        let rows: [AppTypedRow] = (1 ... 200).map { rowIdx in
            let vals: [AppTypedValue] = (0 ..< 200).map { colIdx in
                if colIdx == 0 { return .int64(Int64(rowIdx)) }
                if colIdx == 5 || colIdx == 50 || colIdx == 150 {
                    return .unloaded(
                        byteLen: UInt64(fullEightMiBJson.utf8.count),
                        preview: "{\"wide_col\":\(colIdx),\"row\":\(rowIdx)…}"
                    )
                }
                return .text("r\(rowIdx)_c\(colIdx)")
            }
            return AppTypedRow(values: vals)
        }
        return GridLoadResult(
            columns: columns,
            rows: rows,
            runState: .completed,
            displayState: .normal,
            firstBatchLatencyMs: elapsedMs(since: startTime),
            sessionTz: "UTC"
        )
    }

    private func elapsedMs(since startTime: ContinuousClock.Instant) -> Double {
        let elapsed = startTime.duration(to: .now)
        return Double(elapsed.components.seconds) * 1000.0
            + Double(elapsed.components.attoseconds) / 1e15
    }

    private static func orderColumns() -> [AppColumnMeta] {
        [
            AppColumnMeta(ordinal: 0, name: "id", dialectType: "BIGINT UNSIGNED", nullable: false),
            AppColumnMeta(ordinal: 1, name: "order_no", dialectType: "VARCHAR(64)", nullable: false),
            AppColumnMeta(ordinal: 2, name: "amount", dialectType: "DECIMAL(20,6)", nullable: false),
            AppColumnMeta(ordinal: 3, name: "status", dialectType: "VARCHAR(32)", nullable: false),
            AppColumnMeta(ordinal: 4, name: "customer_note", dialectType: "VARCHAR(255)", nullable: true),
            AppColumnMeta(ordinal: 5, name: "payload_json", dialectType: "MEDIUMTEXT", nullable: true),
            AppColumnMeta(ordinal: 6, name: "created_at", dialectType: "DATETIME(6)", nullable: false),
        ]
    }
}
