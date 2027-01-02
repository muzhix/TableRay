import Foundation

/// Live dual-engine `GridSessionSource` powered exclusively by `EngineClient` (zero `TableRayBridge` import).
///
/// Connects only to local synthetic Docker test containers (`mysql:8.4.4` / `postgres:17.2`).
public actor LiveEngineGridSource: GridSessionSource {
    private struct CollectedStream {
        let columns: [AppColumnMeta]
        let rows: [AppTypedRow]
        let firstBatchMs: Double
    }

    public nonisolated let isDemoSource = false

    private let engine: EngineClient
    private let mysqlPort: UInt16
    private let postgresPort: UInt16
    private let customCaPem: String?

    private var openSessions: [String: AppSessionHandle] = [:]
    private var activeRunId: UInt64?

    public init(
        engine: EngineClient,
        mysqlPort: UInt16 = 13306,
        postgresPort: UInt16 = 15432,
        customCaPem: String? = nil
    ) {
        self.engine = engine
        self.mysqlPort = mysqlPort
        self.postgresPort = postgresPort
        self.customCaPem = customCaPem
    }

    public func catalogEntries() async -> [WorkspaceObjectEntry] {
        PrototypeCatalogs.liveDockerEntries()
    }

    public func loadTable(
        entry: WorkspaceObjectEntry,
        simulatedOverride _: GridDisplayState?
    ) async throws -> GridLoadResult {
        let session = try await ensureSession(for: entry)
        let startTime = ContinuousClock.now
        let run = try engine.startQuery(
            sessionId: session.sessionId,
            sql: entry.defaultQuerySQL,
            rowCap: 10000
        )
        activeRunId = run.runId
        defer {
            engine.closeResult(runId: run.runId)
            if activeRunId == run.runId { activeRunId = nil }
        }

        let collected = try await collectBatches(runId: run.runId, startTime: startTime)
        let events = try await engine.nextEvents(runId: run.runId, lastSeq: 0)
        let finalState = events.last?.state ?? .completed
        return buildLoadResult(
            runId: run.runId,
            stream: collected,
            finalState: finalState,
            sessionTz: session.sessionTz
        )
    }

    public func fetchFullValue(
        entry: WorkspaceObjectEntry,
        row: AppTypedRow,
        column: AppColumnMeta
    ) async throws -> AppTypedValue {
        guard let pkCol = entry.primaryKeyColumn, let pkValue = row.values.first else {
            throw AppEngineError(
                category: .protocol,
                uiDetail: "当前表缺少主键标识，无法按需拉取完整值。",
                nextAction: "请选择包含主键的表。"
            )
        }
        let session = try await ensureSession(for: entry)
        let rowId = AppRowIdentity(
            target: entry.identity,
            pkValues: [AppNamedTypedValue(columnName: pkCol, value: pkValue)]
        )
        return try await engine.fetchCellFullValue(
            sessionId: session.sessionId,
            rowId: rowId,
            columnName: column.name
        )
    }

    public func cancelActiveRun() async {
        guard let runId = activeRunId else { return }
        _ = try? await engine.cancelRun(runId: runId)
    }

    public func closeAllSessions() async {
        let sessions = openSessions.values
        openSessions.removeAll()
        for session in sessions {
            _ = try? await engine.closeSession(sessionId: session.sessionId)
        }
    }

    private func collectBatches(
        runId: UInt64,
        startTime: ContinuousClock.Instant
    ) async throws -> CollectedStream {
        var columns: [AppColumnMeta] = []
        var rows: [AppTypedRow] = []
        var firstBatchMs: Double = 0
        var gotFirst = false

        while let batch = try await engine.readNextLiveBatch(runId: runId) {
            if !gotFirst {
                let elapsed = startTime.duration(to: .now)
                firstBatchMs = Double(elapsed.components.seconds) * 1000.0
                    + Double(elapsed.components.attoseconds) / 1e15
                gotFirst = true
            }
            if columns.isEmpty, !batch.columns.isEmpty {
                columns = batch.columns
            }
            rows.append(contentsOf: batch.rows)
        }
        return CollectedStream(columns: columns, rows: rows, firstBatchMs: firstBatchMs)
    }

    private func buildLoadResult(
        runId: UInt64,
        stream: CollectedStream,
        finalState: AppRunState,
        sessionTz: String
    ) -> GridLoadResult {
        if finalState == .failed, let runErr = engine.liveRunError(runId: runId) {
            let displayState: GridDisplayState = switch runErr.category {
            case .permission: .permissionDenied(detail: "当前账号无权查看该对象（\(runErr.uiDetail)）")
            case .network: .disconnected(detail: "连接已断开（\(runErr.uiDetail)）")
            default: .disconnected(detail: runErr.uiDetail)
            }
            return GridLoadResult(
                columns: stream.columns,
                rows: stream.rows,
                runState: .failed,
                displayState: displayState,
                firstBatchLatencyMs: stream.firstBatchMs,
                sessionTz: sessionTz
            )
        }

        let displayState: GridDisplayState = if finalState == .truncated {
            .truncated(rowsRead: UInt64(stream.rows.count))
        } else if stream.rows.isEmpty {
            .empty
        } else {
            .normal
        }
        return GridLoadResult(
            columns: stream.columns,
            rows: stream.rows,
            runState: finalState,
            displayState: displayState,
            firstBatchLatencyMs: stream.firstBatchMs,
            sessionTz: sessionTz
        )
    }

    private func ensureSession(for entry: WorkspaceObjectEntry) async throws -> AppSessionHandle {
        let key = "\(entry.identity.connectionId):\(entry.identity.database)"
        if let existing = openSessions[key] {
            return existing
        }
        let tlsPolicy: AppTlsPolicy = if let customCaPem {
            .verifyFull(customCaPem: customCaPem)
        } else {
            .requiredNoVerify
        }
        let port = entry.dialect == .mysql ? mysqlPort : postgresPort
        let req = AppSessionConnectRequest(
            connectionId: entry.identity.connectionId,
            configRevision: entry.identity.configRevision,
            engineKind: entry.dialect,
            host: "localhost",
            port: port,
            username: "tableray_ro",
            password: "tableray_m0_ro_pass",
            database: entry.identity.database,
            schema: entry.identity.schema,
            tlsPolicy: tlsPolicy,
            safetyProfile: .readOnlyGuard,
            purpose: .browse
        )
        let handle = try await engine.openSession(req)
        openSessions[key] = handle
        return handle
    }
}
