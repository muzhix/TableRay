import Foundation
@preconcurrency import TableRayBridge

/// Internal DTO mapper isolated under `Services/EngineClient*` so no UI module imports `TableRayBridge`.
enum EngineBridgeMapper {
    static func toFfiConnectRequest(_ req: AppSessionConnectRequest) -> FfiSessionConnectRequest {
        FfiSessionConnectRequest(
            connectionId: req.connectionId,
            configRevision: req.configRevision,
            engineKind: toFfiEngineKind(req.engineKind),
            host: req.host,
            port: req.port,
            username: req.username,
            password: req.password,
            database: req.database,
            schema: req.schema,
            tlsPolicy: toFfiTls(req.tlsPolicy),
            sshPolicy: EngineM4BridgeMapper.toFfiSshPolicy(req.sshPolicy),
            sshPassword: req.sshPassword,
            safetyProfile: toFfiSafety(req.safetyProfile),
            purpose: toFfiPurpose(req.purpose),
            timezonePolicy: nil
        )
    }

    static func fromFfiSessionHandle(_ out: FfiSessionHandle) -> AppSessionHandle {
        AppSessionHandle(
            sessionId: out.sessionId,
            sessionGen: out.sessionGen,
            engineKind: fromFfiEngineKind(out.engineKind),
            purpose: fromFfiPurpose(out.purpose),
            sessionTz: out.sessionTz,
            backendId: out.backendId
        )
    }

    static func fromFfiDriverDescriptor(_ desc: FfiDriverDescriptor) -> AppDriverDescriptor {
        AppDriverDescriptor(
            engineKind: fromFfiEngineKind(desc.engineKind),
            driverCrate: desc.driverCrate,
            targetServerBaseline: desc.targetServerBaseline,
            defaultPort: desc.defaultPort,
            usesSchemaNamespace: desc.usesSchemaNamespace,
            defaultSchemaName: desc.defaultSchemaName,
            requiresReconnectOnDatabaseSwitch: desc.requiresReconnectOnDatabaseSwitch
        )
    }

    static func fromFfiRunEvent(_ event: FfiRunEvent) -> AppRunEvent {
        AppRunEvent(
            sessionGen: event.sessionGen,
            runId: event.runId,
            seq: event.seq,
            state: fromFfiRunState(event.state),
            rowsRead: event.rowsRead,
            message: event.message
        )
    }

    static func toFfiRowIdentity(_ rowId: AppRowIdentity) -> FfiRowIdentity {
        FfiRowIdentity(
            target: FfiObjectIdentity(
                connectionId: rowId.target.connectionId,
                configRevision: rowId.target.configRevision,
                accountContext: rowId.target.accountContext,
                database: rowId.target.database,
                schema: rowId.target.schema,
                objectType: toFfiObjectType(rowId.target.objectType),
                objectName: rowId.target.objectName
            ),
            pkValues: rowId.pkValues.map {
                FfiNamedTypedValue(
                    columnName: $0.columnName,
                    value: toFfiTypedValue($0.value)
                )
            }
        )
    }

    static func fromFfiBatch(_ batch: FfiTypedBatch) -> AppTypedBatch {
        AppTypedBatch(
            batchSeq: batch.batchSeq,
            columns: batch.columns.map {
                AppColumnMeta(
                    ordinal: $0.ordinal,
                    name: $0.name,
                    dialectType: $0.dialectType,
                    nullable: $0.nullable
                )
            },
            rows: batch.rows.map { row in
                AppTypedRow(values: row.values.map(fromFfiTypedValue))
            },
            approxBytes: batch.approxBytes,
            isLast: batch.isLast
        )
    }

    static func fromFfiTypedValue(_ value: FfiTypedValue) -> AppTypedValue {
        switch value {
        case .null: .null
        case .emptyString: .emptyString
        case .dbDefault: .dbDefault
        case let .int64(intVal): .int64(intVal)
        case let .uInt64(uintVal): .uint64(uintVal)
        case let .text(textVal): .text(textVal)
        default: fromFfiRichValue(value)
        }
    }

    private static func fromFfiRichValue(_ value: FfiTypedValue) -> AppTypedValue {
        switch value {
        case let .unloaded(byteLen, preview):
            .unloaded(byteLen: byteLen, preview: preview)
        case let .decimal(raw, scale):
            .decimal(raw: raw, scale: scale)
        case let .temporal(raw, precision, tzContext):
            .temporal(raw: raw, precision: precision, tzContext: tzContext)
        case let .blob(bytes, totalLen):
            .blob(bytes: bytes, totalLen: totalLen)
        case let .unknown(rawBytes, dialectType):
            .unknown(rawBytes: rawBytes, dialectType: dialectType)
        default:
            .null
        }
    }

    static func toFfiTypedValue(_ value: AppTypedValue) -> FfiTypedValue {
        switch value {
        case .null: .null
        case .emptyString: .emptyString
        case .dbDefault: .dbDefault
        case let .int64(intVal): .int64(value: intVal)
        case let .uint64(uintVal): .uInt64(value: uintVal)
        case let .text(textVal): .text(value: textVal)
        default: toFfiRichValue(value)
        }
    }

    private static func toFfiRichValue(_ value: AppTypedValue) -> FfiTypedValue {
        switch value {
        case let .unloaded(byteLen, preview):
            .unloaded(byteLen: byteLen, preview: preview)
        case let .decimal(raw, scale):
            .decimal(raw: raw, scale: scale)
        case let .temporal(raw, precision, tzContext):
            .temporal(raw: raw, precision: precision, tzContext: tzContext)
        case let .blob(bytes, totalLen):
            .blob(bytes: bytes, totalLen: totalLen)
        case let .unknown(rawBytes, dialectType):
            .unknown(rawBytes: rawBytes, dialectType: dialectType)
        default:
            .null
        }
    }

    static func toFfiEngineKind(_ engineKind: AppEngineKind) -> FfiEngineKind {
        switch engineKind {
        case .mysql: .mySql
        case .postgres: .postgres
        }
    }

    static func fromFfiEngineKind(_ engineKind: FfiEngineKind) -> AppEngineKind {
        switch engineKind {
        case .mySql: .mysql
        case .postgres: .postgres
        }
    }

    static func toFfiSafety(_ safety: AppSafetyProfile) -> FfiSafetyProfile {
        switch safety {
        case .standard: .standard
        case .protected: .protected
        case .readOnlyGuard: .readOnlyGuard
        }
    }

    static func toFfiTls(_ tls: AppTlsPolicy) -> FfiTlsPolicy {
        switch tls {
        case let .verifyFull(pem): .verifyFull(customCaPem: pem)
        case let .verifyCa(pem): .verifyCa(customCaPem: pem)
        case .requiredNoVerify: .requiredNoVerify
        case .disabled: .disabled
        }
    }

    static func toFfiPurpose(_ purpose: AppSessionPurpose) -> FfiSessionPurpose {
        switch purpose {
        case .browse: .browse
        case .query: .query
        case .metadata: .metadata
        case .apply: .apply
        case .control: .control
        }
    }

    static func fromFfiPurpose(_ purpose: FfiSessionPurpose) -> AppSessionPurpose {
        switch purpose {
        case .browse: .browse
        case .query: .query
        case .metadata: .metadata
        case .apply: .apply
        case .control: .control
        }
    }

    static func toFfiObjectType(_ objectType: AppObjectType) -> FfiObjectType {
        switch objectType {
        case .table: .table
        case .view: .view
        case .index: .index
        case .routine: .routine
        case .schema: .schema
        }
    }

    static func fromFfiRunState(_ state: FfiRunState) -> AppRunState {
        switch state {
        case .queued: .queued
        case .running: .running
        case .streaming: .streaming
        case .completed: .completed
        case .truncated: .truncated
        case .failed: .failed
        case .cancelRequested: .cancelRequested
        case .cancelled: .cancelled
        case .unknownAfterDisconnect: .unknownAfterDisconnect
        }
    }

    static func mapError(_ error: Error) -> AppEngineError {
        if let ffiErr = error as? FfiError {
            switch ffiErr {
            case let .Engine(
                category, _, _, _, _, safeToRetry, nextAction, uiDetail, _
            ):
                return AppEngineError(
                    category: fromFfiCategory(category),
                    uiDetail: uiDetail,
                    nextAction: nextAction,
                    safeToRetry: safeToRetry
                )
            }
        }
        return AppEngineError(
            category: .internal,
            uiDetail: error.localizedDescription,
            nextAction: "Retry the operation."
        )
    }

    private static func fromFfiCategory(_ category: FfiErrorCategory) -> AppErrorCategory {
        switch category {
        case .network: .network
        case .auth: .auth
        case .permission: .permission
        case .syntax: .syntax
        case .constraint: .constraint
        case .conflict: .conflict
        case .cancelled: .cancelled
        case .protocol: .protocol
        case .unknownCommit: .unknownCommit
        case .internal: .internal
        }
    }
}
