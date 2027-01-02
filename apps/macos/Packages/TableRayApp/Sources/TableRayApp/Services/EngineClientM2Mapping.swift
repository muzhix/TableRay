import Foundation
@preconcurrency import TableRayBridge

/// M2 UniFFI DTO converters (profiles, capabilities, metadata, browse) isolated under `Services/EngineClient*`.
enum EngineM2BridgeMapper {
    static func fromFfiProfile(_ profile: FfiConnectionProfile) -> AppConnectionProfile {
        AppConnectionProfile(
            connectionId: profile.connectionId,
            name: profile.name,
            groupName: profile.groupName,
            environmentTag: fromFfiEnvTag(profile.environmentTag),
            safetyProfile: fromFfiSafety(profile.safetyProfile),
            engineKind: EngineBridgeMapper.fromFfiEngineKind(profile.engineKind),
            host: profile.host,
            port: profile.port,
            username: profile.username,
            defaultDatabase: profile.defaultDatabase,
            timezonePolicy: profile.timezonePolicy,
            tlsPolicy: fromFfiTls(profile.tlsPolicy),
            sshPolicy: EngineM4BridgeMapper.fromFfiSshPolicy(profile.sshPolicy),
            credentialRef: profile.credentialRef,
            configRevision: profile.configRevision,
            updatedAt: profile.updatedAt
        )
    }

    static func toFfiDraft(_ draft: AppProfileDraft) -> FfiProfileDraft {
        FfiProfileDraft(
            connectionId: draft.connectionId,
            name: draft.name,
            groupName: draft.groupName,
            environmentTag: toFfiEnvTag(draft.environmentTag),
            safetyProfile: EngineBridgeMapper.toFfiSafety(draft.safetyProfile),
            engineKind: EngineBridgeMapper.toFfiEngineKind(draft.engineKind),
            host: draft.host,
            port: draft.port,
            username: draft.username,
            defaultDatabase: draft.defaultDatabase,
            timezonePolicy: draft.timezonePolicy,
            tlsPolicy: EngineBridgeMapper.toFfiTls(draft.tlsPolicy),
            sshPolicy: EngineM4BridgeMapper.toFfiSshPolicy(draft.sshPolicy),
            credentialRef: draft.credentialRef
        )
    }

    static func fromFfiTestResult(_ res: FfiConnectionTestResult) -> AppConnectionTestResult {
        AppConnectionTestResult(
            isOk: res.ok,
            failureKind: res.failureKind.map(fromFfiFailureKind),
            serverVersion: res.serverVersion,
            baselineVerified: res.baselineVerified,
            supportTier: res.supportTier.map(fromFfiSupportTier),
            serverFlavorLabel: res.serverFlavorLabel,
            degradedReasons: res.degradedReasons,
            tlsActive: res.tlsActive,
            sessionTz: res.sessionTz,
            accountContext: res.accountContext,
            summary: res.summary,
            nextAction: res.nextAction
        )
    }

    static func fromFfiCapabilityMatrix(_ mat: FfiCapabilityMatrix) -> AppCapabilityMatrix {
        AppCapabilityMatrix(
            engineKind: EngineBridgeMapper.fromFfiEngineKind(mat.engineKind),
            serverVersion: mat.serverVersion,
            parsedVersion: mat.parsedVersion.map(fromFfiServerVersion),
            serverFlavorLabel: mat.serverFlavorLabel,
            supportTier: fromFfiSupportTier(mat.supportTier),
            degradedReasons: mat.degradedReasons,
            baselineVerified: mat.baselineVerified,
            accountContext: mat.accountContext,
            safetyProfile: fromFfiSafety(mat.safetyProfile),
            serverReadOnlyEnforced: mat.serverReadOnlyEnforced,
            browseData: fromFfiCapLevel(mat.browseData),
            executeQuery: fromFfiCapLevel(mat.executeQuery),
            rowEdit: fromFfiCapLevel(mat.rowEdit),
            singleTableDdl: fromFfiCapLevel(mat.singleTableDdl),
            crossEnvCompare: fromFfiCapLevel(mat.crossEnvCompare),
            exportData: fromFfiCapLevel(mat.exportData),
            importData: fromFfiCapLevel(mat.importData)
        )
    }

    static func fromFfiSupportTier(_ tier: FfiSupportTier) -> AppSupportTier {
        switch tier {
        case .tier1Verified: .tier1Verified
        case .tier2CompatibleDegraded: .tier2CompatibleDegraded
        case .tier3ReadOnlyFallback: .tier3ReadOnlyFallback
        }
    }

    static func fromFfiServerVersion(_ ver: FfiServerVersion) -> AppServerVersion {
        AppServerVersion(
            major: ver.major,
            minor: ver.minor,
            patch: ver.patch,
            raw: ver.raw,
            flavorCode: ver.flavorCode,
            flavorLabel: ver.flavorLabel
        )
    }

    static func fromFfiObjectIdentity(_ obj: FfiObjectIdentity) -> AppObjectIdentity {
        AppObjectIdentity(
            connectionId: obj.connectionId,
            configRevision: obj.configRevision,
            accountContext: obj.accountContext,
            database: obj.database,
            schema: obj.schema,
            objectType: fromFfiObjectType(obj.objectType),
            objectName: obj.objectName
        )
    }

    static func toFfiObjectIdentity(_ obj: AppObjectIdentity) -> FfiObjectIdentity {
        FfiObjectIdentity(
            connectionId: obj.connectionId,
            configRevision: obj.configRevision,
            accountContext: obj.accountContext,
            database: obj.database,
            schema: obj.schema,
            objectType: EngineBridgeMapper.toFfiObjectType(obj.objectType),
            objectName: obj.objectName
        )
    }

    static func fromFfiObjectSummary(_ item: FfiObjectSummary) -> AppObjectSummary {
        AppObjectSummary(
            identity: fromFfiObjectIdentity(item.identity),
            estimatedRows: item.estimatedRows,
            comment: item.comment,
            isAccessible: item.isAccessible
        )
    }

    static func fromFfiTableKeyInfo(_ info: FfiTableKeyInfo) -> AppTableKeyInfo {
        AppTableKeyInfo(
            primaryKeyColumns: info.primaryKeyColumns,
            columns: info.columns.map(fromFfiColumnMeta),
            isPartitionedParent: info.isPartitionedParent,
            isForeignTable: info.isForeignTable
        )
    }

    static func toFfiBrowseSpec(_ spec: AppBrowseSpec) -> FfiBrowseSpec {
        FfiBrowseSpec(
            target: toFfiObjectIdentity(spec.target),
            filters: spec.filters.map {
                FfiFilterCondition(
                    columnName: $0.columnName,
                    operator: toFfiFilterOp($0.filterOp),
                    value: $0.value.map(EngineBridgeMapper.toFfiTypedValue)
                )
            },
            sorts: spec.sorts.map { FfiSortSpec(columnName: $0.columnName, ascending: $0.ascending) },
            pageSize: spec.pageSize,
            pageOffset: spec.pageOffset,
            cursorPkValues: spec.cursorPkValues?.map {
                FfiNamedTypedValue(
                    columnName: $0.columnName,
                    value: EngineBridgeMapper.toFfiTypedValue($0.value)
                )
            }
        )
    }

    static func fromFfiBrowsePage(_ page: FfiBrowsePageResult) -> AppBrowsePageResult {
        let stability: AppPaginationStability = switch page.stability {
        case let .stablePrimaryKey(pkColumns):
            .stablePrimaryKey(pkColumns: pkColumns)
        case let .unstableNoPrimaryKey(notice):
            .unstableNoPrimaryKey(notice: notice)
        }
        return AppBrowsePageResult(
            columns: page.columns.map(fromFfiColumnMeta),
            rows: page.rows.map { AppTypedRow(values: $0.values.map(EngineBridgeMapper.fromFfiTypedValue)) },
            pkColumns: page.pkColumns,
            stability: stability,
            hasNext: page.hasNext,
            hasPrev: page.hasPrev,
            pageOffset: page.pageOffset,
            sessionTz: page.sessionTz
        )
    }

    static func fromFfiColumnMeta(_ col: FfiColumnMeta) -> AppColumnMeta {
        AppColumnMeta(ordinal: col.ordinal, name: col.name, dialectType: col.dialectType, nullable: col.nullable)
    }

    private static func fromFfiEnvTag(_ tag: FfiEnvironmentTag) -> EnvironmentTag {
        let tone: EnvironmentTone = switch tag.colorToken {
        case .blue, .purple, .gray: .dev
        case .teal: .test
        case .orange: .staging
        case .red: .prod
        }
        return EnvironmentTag(id: "env_\(tone.rawValue)", name: tag.name, symbolName: tag.symbolName, tone: tone)
    }

    private static func toFfiEnvTag(_ tag: EnvironmentTag) -> FfiEnvironmentTag {
        let token: FfiSemanticColorToken = switch tag.tone {
        case .dev: .blue
        case .test: .teal
        case .staging: .orange
        case .prod: .red
        }
        return FfiEnvironmentTag(name: tag.name, symbolName: tag.symbolName, colorToken: token)
    }

    private static func fromFfiSafety(_ val: FfiSafetyProfile) -> AppSafetyProfile {
        switch val {
        case .standard: .standard
        case .protected: .protected
        case .readOnlyGuard: .readOnlyGuard
        }
    }

    private static func fromFfiTls(_ tls: FfiTlsPolicy) -> AppTlsPolicy {
        switch tls {
        case let .verifyFull(pem): .verifyFull(customCaPem: pem)
        case let .verifyCa(pem): .verifyCa(customCaPem: pem)
        case .requiredNoVerify: .requiredNoVerify
        case .disabled: .disabled
        }
    }

    private static func fromFfiObjectType(_ obj: FfiObjectType) -> AppObjectType {
        switch obj {
        case .table: .table
        case .view: .view
        case .index: .index
        case .routine: .routine
        case .schema: .schema
        }
    }

    private static func fromFfiCapLevel(_ lvl: FfiCapabilityLevel) -> AppCapabilityLevel {
        switch lvl {
        case let .unavailable(reason): .unavailable(reason: reason)
        case .readOnly: .readOnly
        case .planOnly: .planOnly
        case .executable: .executable
        case .verifiable: .verifiable
        }
    }

    private static func fromFfiFailureKind(_ kind: FfiConnectionTestFailureKind) -> AppConnectionTestFailureKind {
        switch kind {
        case .network: .network
        case .tlsVerification: .tlsVerification
        case .sshHostKey: .sshHostKey
        case .auth: .auth
        case .permission: .permission
        }
    }

    private static func toFfiFilterOp(_ opVal: AppFilterOperator) -> FfiFilterOperator {
        switch opVal {
        case .equal: .eq
        case .notEqual: .notEq
        case .lessThan: .lt
        case .lessThanOrEqual: .lte
        case .greaterThan: .gt
        case .greaterThanOrEqual: .gte
        case .like: .like
        case .ilike: .iLike
        case .isNull: .isNull
        case .isNotNull: .isNotNull
        }
    }
}
