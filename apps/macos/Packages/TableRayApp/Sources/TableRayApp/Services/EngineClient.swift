import Foundation
@preconcurrency import TableRayBridge

/// Exclusive UniFFI adapter isolating the rest of `TableRayApp` from `TableRayBridge` (ADR-0003).
public final class EngineClient: @unchecked Sendable {
    let handle: CoreEngineHandle

    public init(dataDir: URL) throws {
        do {
            handle = try CoreEngineHandle(dataDir: dataDir.path)
            let info = handle.engineInfo()
            AppDriverDescriptorRegistry.update(info.drivers.map(EngineBridgeMapper.fromFfiDriverDescriptor))
            AppEngineCatalogRegistry
                .update(handle.listEngineCatalog().map(EngineBridgeMapper.fromFfiEngineCatalogEntry))
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    public func listEngineCatalog() -> [AppEngineCatalogEntry] {
        let entries = handle.listEngineCatalog().map(EngineBridgeMapper.fromFfiEngineCatalogEntry)
        AppEngineCatalogRegistry.update(entries)
        return entries
    }

    public func parseConnectionUri(_ uri: String) throws -> AppParsedConnectionUri {
        do {
            let parsed = try handle.parseConnectionUri(uri: uri)
            return EngineBridgeMapper.fromFfiParsedConnectionUri(parsed)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    public func ping() -> String {
        handle.ping()
    }

    public func engineMetadata() -> AppEngineMetadata {
        let info = handle.engineInfo()
        let drivers = info.drivers.map(EngineBridgeMapper.fromFfiDriverDescriptor)
        AppDriverDescriptorRegistry.update(drivers)
        return AppEngineMetadata(
            engineVersion: info.engineVersion,
            contractNamespace: info.contractNamespace,
            dataDir: info.dataDir,
            driverSummaries: info.drivers.map { "\($0.driverCrate) (\($0.targetServerBaseline))" },
            drivers: drivers
        )
    }

    public func openSession(_ req: AppSessionConnectRequest) async throws -> AppSessionHandle {
        do {
            let ffiReq = EngineBridgeMapper.toFfiConnectRequest(req)
            let out = try await handle.openSession(req: ffiReq)
            return EngineBridgeMapper.fromFfiSessionHandle(out)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    public func closeSession(sessionId: UInt64) async throws -> Bool {
        do {
            let outcome = try await handle.closeSession(sessionId: sessionId)
            return outcome.closed
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    public func startQuery(
        sessionId: UInt64,
        sql: String,
        rowCap: UInt64? = 10000
    ) throws -> AppRunHandle {
        do {
            let out = try handle.startQuery(sessionId: sessionId, sql: sql, rowCap: rowCap)
            return AppRunHandle(
                runId: out.runId,
                sessionId: out.sessionId,
                sessionGen: out.sessionGen
            )
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    public func cancelRun(runId: UInt64) async throws -> AppRunState {
        do {
            let receipt = try await handle.cancelRun(runId: runId)
            return EngineBridgeMapper.fromFfiRunState(receipt.state)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    public func nextEvents(runId: UInt64, lastSeq: UInt64) async throws -> [AppRunEvent] {
        do {
            let events = try await handle.nextEvents(runId: runId, lastSeq: lastSeq)
            return events.map(EngineBridgeMapper.fromFfiRunEvent)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    public func readNextLiveBatch(runId: UInt64) async throws -> AppTypedBatch? {
        do {
            guard let batch = try await handle.readNextLiveBatch(runId: runId) else {
                return nil
            }
            return EngineBridgeMapper.fromFfiBatch(batch)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    public func liveRunError(runId: UInt64) -> AppEngineError? {
        handle.liveRunError(runId: runId).map(EngineBridgeMapper.mapError)
    }

    public func fetchCellFullValue(
        sessionId: UInt64,
        rowId: AppRowIdentity,
        columnName: String
    ) async throws -> AppTypedValue {
        do {
            let ffiRowId = EngineBridgeMapper.toFfiRowIdentity(rowId)
            let value = try await handle.fetchCellFullValue(
                sessionId: sessionId,
                rowId: ffiRowId,
                columnName: columnName
            )
            return EngineBridgeMapper.fromFfiTypedValue(value)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    @discardableResult
    public func closeResult(runId: UInt64) -> Bool {
        handle.closeResult(runId: runId)
    }

    /// Runs the Spike S2 cross-FFI benchmark (`100,000 rows x 20 cols`, 20 rounds by default).
    public func runSyntheticStreamBenchmark(
        totalRows: UInt64 = 100_000,
        columnCount: UInt32 = 20,
        rounds: Int = 20,
        warmupRounds: Int = 1
    ) async throws -> SyntheticBatchBenchReport {
        var firstBatchMs: [Double] = []
        var fullStreamMs: [Double] = []
        firstBatchMs.reserveCapacity(rounds)
        fullStreamMs.reserveCapacity(rounds)

        let totalRounds = max(0, warmupRounds) + max(0, rounds)
        for round in 0 ..< totalRounds {
            let runId = try handle.startSyntheticStream(
                totalRows: totalRows,
                columnCount: columnCount
            )
            let startTime = ContinuousClock.now
            _ = try await handle.nextEvents(runId: runId, lastSeq: 0)

            var cursor: UInt64 = 0
            var batchIdx = 0
            var firstBatchElapsedMs = 0.0
            while true {
                let ffiBatch = try handle.readBatch(
                    runId: runId,
                    cursor: cursor,
                    maxRows: 512,
                    maxBytes: 1_048_576
                )
                let decoded = EngineBridgeMapper.fromFfiBatch(ffiBatch)
                if batchIdx == 0 {
                    firstBatchElapsedMs = Self.durationToMs(startTime.duration(to: .now))
                }
                cursor += UInt64(decoded.rows.count)
                batchIdx += 1
                if decoded.isLast {
                    break
                }
            }
            let fullElapsedMs = Self.durationToMs(startTime.duration(to: .now))
            _ = handle.closeStream(runId: runId)
            if round >= warmupRounds {
                firstBatchMs.append(firstBatchElapsedMs)
                fullStreamMs.append(fullElapsedMs)
            }
        }

        firstBatchMs.sort()
        fullStreamMs.sort()

        return SyntheticBatchBenchReport(
            rounds: rounds,
            firstBatchP50Ms: Self.percentile(firstBatchMs, 0.50),
            firstBatchP95Ms: Self.percentile(firstBatchMs, 0.95),
            firstBatchMaxMs: firstBatchMs.last ?? 0,
            fullStreamP50Ms: Self.percentile(fullStreamMs, 0.50),
            fullStreamP95Ms: Self.percentile(fullStreamMs, 0.95)
        )
    }

    private static func durationToMs(_ duration: Duration) -> Double {
        let comps = duration.components
        return Double(comps.seconds) * 1000.0 + Double(comps.attoseconds) / 1e15
    }

    private static func percentile(_ sorted: [Double], _ ratio: Double) -> Double {
        guard !sorted.isEmpty else { return 0 }
        let idx = min(sorted.count - 1, max(0, Int(ceil(Double(sorted.count) * ratio)) - 1))
        return sorted[idx]
    }
}
