import Foundation
@preconcurrency import TableRayBridge

/// M2 extension on `EngineClient` exposing profile governance, lazy metadata, stable-key browse,
/// multi-resultset SQL execution, transaction control, history, and verification APIs.
public extension EngineClient {
    func listProfiles() throws -> [AppConnectionProfile] {
        do {
            return try handle.listProfiles().map(EngineM2BridgeMapper.fromFfiProfile)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func saveProfile(_ draft: AppProfileDraft) throws -> AppSaveProfileResult {
        do {
            let res = try handle.saveProfile(draft: EngineM2BridgeMapper.toFfiDraft(draft))
            return AppSaveProfileResult(
                profile: EngineM2BridgeMapper.fromFfiProfile(res.profile),
                revisionIncremented: res.revisionIncremented
            )
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    @discardableResult
    func deleteProfile(connectionId: String) throws -> Bool {
        do {
            return try handle.deleteProfile(connectionId: connectionId)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func testConnection(_ req: AppSessionConnectRequest) async -> AppConnectionTestResult {
        let ffiReq = EngineBridgeMapper.toFfiConnectRequest(req)
        let out = await handle.testConnection(req: ffiReq)
        return EngineM2BridgeMapper.fromFfiTestResult(out)
    }

    func exportProfilesSanitized(selectedIds: [String] = []) throws -> String {
        do {
            return try handle.exportProfilesSanitized(selectedIds: selectedIds)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func importProfilesSanitized(jsonPayload: String) throws -> [AppConnectionProfile] {
        do {
            return try handle.importProfilesSanitized(jsonPayload: jsonPayload)
                .map(EngineM2BridgeMapper.fromFfiProfile)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func loadWorkspaceLayout(connectionId: String) throws -> AppWorkspaceLayoutRecord? {
        do {
            guard let rec = try handle.loadWorkspaceLayout(connectionId: connectionId) else {
                return nil
            }
            return AppWorkspaceLayoutRecord(
                workspaceId: rec.workspaceId,
                connectionId: rec.connectionId,
                openDocumentsJson: rec.openDocumentsJson,
                tableViewPrefsJson: rec.tableViewPrefsJson,
                panelGeometryJson: rec.panelGeometryJson,
                updatedAt: rec.updatedAt
            )
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    @discardableResult
    func saveWorkspaceLayout(
        connectionId: String,
        openDocumentsJson: String,
        tableViewPrefsJson: String,
        panelGeometryJson: String
    ) throws -> AppWorkspaceLayoutRecord {
        do {
            let rec = try handle.saveWorkspaceLayout(
                connectionId: connectionId,
                openDocumentsJson: openDocumentsJson,
                tableViewPrefsJson: tableViewPrefsJson,
                panelGeometryJson: panelGeometryJson
            )
            return AppWorkspaceLayoutRecord(
                workspaceId: rec.workspaceId,
                connectionId: rec.connectionId,
                openDocumentsJson: rec.openDocumentsJson,
                tableViewPrefsJson: rec.tableViewPrefsJson,
                panelGeometryJson: rec.panelGeometryJson,
                updatedAt: rec.updatedAt
            )
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func listQueryHistory(connectionId: String? = nil, limit: UInt32 = 100) throws -> [AppQueryHistoryEntry] {
        do {
            return try handle.listQueryHistory(connectionId: connectionId, limit: limit).map {
                AppQueryHistoryEntry(
                    historyId: $0.historyId,
                    connectionId: $0.connectionId,
                    databaseName: $0.databaseName,
                    sqlText: $0.sqlText,
                    executionStatus: $0.executionStatus,
                    durationMs: $0.durationMs,
                    executedAt: $0.executedAt
                )
            }
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func listOpenVerifications() throws -> [AppVerificationItem] {
        do {
            return try handle.listOpenVerifications().map(EngineM2BridgeMapper.fromFfiVerification)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func clearVerificationManually(verificationId: String, reason: String) throws -> AppVerificationItem {
        do {
            let item = try handle.clearVerificationManually(verificationId: verificationId, reason: reason)
            return EngineM2BridgeMapper.fromFfiVerification(item)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func inspectCapabilities(sessionId: UInt64) async throws -> AppCapabilityMatrix {
        do {
            let out = try await handle.inspectCapabilities(sessionId: sessionId)
            return EngineM2BridgeMapper.fromFfiCapabilityMatrix(out)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func listDatabases(sessionId: UInt64) async throws -> [AppDatabaseEntry] {
        do {
            return try await handle.listDatabases(sessionId: sessionId).map {
                AppDatabaseEntry(name: $0.name, isSystem: $0.isSystem, accessible: $0.accessible)
            }
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func listSchemas(sessionId: UInt64, database: String) async throws -> [AppSchemaNamespaceEntry] {
        do {
            return try await handle.listSchemas(sessionId: sessionId, database: database).map {
                AppSchemaNamespaceEntry(name: $0.name, isSystem: $0.isSystem, isDefault: $0.isDefault)
            }
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func listObjects(
        sessionId: UInt64,
        connectionId: String,
        configRevision: UInt64,
        database: String,
        schema: String?
    ) async throws -> [AppObjectSummary] {
        do {
            return try await handle.listObjects(
                sessionId: sessionId,
                connectionId: connectionId,
                configRevision: configRevision,
                database: database,
                schema: schema
            ).map(EngineM2BridgeMapper.fromFfiObjectSummary)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func describeTableKeys(sessionId: UInt64, target: AppObjectIdentity) async throws -> AppTableKeyInfo {
        do {
            let info = try await handle.describeTableKeys(
                sessionId: sessionId,
                target: EngineM2BridgeMapper.toFfiObjectIdentity(target)
            )
            return EngineM2BridgeMapper.fromFfiTableKeyInfo(info)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func browseTable(sessionId: UInt64, spec: AppBrowseSpec) async throws -> AppBrowsePageResult {
        do {
            let page = try await handle.browseTable(
                sessionId: sessionId,
                spec: EngineM2BridgeMapper.toFfiBrowseSpec(spec)
            )
            return EngineM2BridgeMapper.fromFfiBrowsePage(page)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func executeSqlMulti(
        sessionId: UInt64,
        dialect: AppDialect,
        fullSql: String,
        scope: AppExecScope,
        rowCap: UInt64? = 10000
    ) async throws -> AppMultiResultExecutionReport {
        do {
            let report = try await handle.executeSqlMulti(
                sessionId: sessionId,
                dialect: EngineBridgeMapper.toFfiDialect(dialect),
                fullSql: fullSql,
                scope: EngineM2BridgeMapper.toFfiExecScope(scope),
                rowCap: rowCap
            )
            return EngineM2BridgeMapper.fromFfiMultiReport(report)
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func commitTx(sessionId: UInt64) async throws -> AppTransactionState {
        do {
            return try await EngineM2BridgeMapper.fromFfiTxState(handle.commitTx(sessionId: sessionId))
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func rollbackTx(sessionId: UInt64) async throws -> AppTransactionState {
        do {
            return try await EngineM2BridgeMapper.fromFfiTxState(handle.rollbackTx(sessionId: sessionId))
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }

    func sessionStatus(sessionId: UInt64) async throws -> AppSessionStatusSnapshot {
        do {
            let snap = try await handle.sessionStatus(sessionId: sessionId)
            return AppSessionStatusSnapshot(
                sessionId: snap.sessionId,
                sessionGen: snap.sessionGen,
                dialect: EngineBridgeMapper.fromFfiDialect(snap.dialect),
                purpose: EngineBridgeMapper.fromFfiPurpose(snap.purpose),
                transactionState: EngineM2BridgeMapper.fromFfiTxState(snap.transactionState),
                currentDatabase: snap.currentDatabase,
                currentSearchPath: snap.currentSearchPath,
                sessionTz: snap.sessionTz,
                disconnectedTransactionLost: snap.disconnectedTransactionLost
            )
        } catch {
            throw EngineBridgeMapper.mapError(error)
        }
    }
}
