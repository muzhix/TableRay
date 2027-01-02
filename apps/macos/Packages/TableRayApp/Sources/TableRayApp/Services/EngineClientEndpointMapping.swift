import Foundation
@preconcurrency import TableRayBridge

/// Polymorphic endpoint, catalog, and URI bridge converters isolated under `Services/EngineClient*`.
extension EngineBridgeMapper {
    static func toFfiEngineKind(_ engineKind: AppEngineKind) -> FfiEngineKind {
        switch engineKind {
        case .mysql: .mySql
        case .postgres: .postgres
        case .mariadb: .mariaDb
        case .sqlite: .sqlite
        case .duckdb: .duckDb
        case .libsql: .libSql
        case .cockroachdb: .cockroachDb
        case .redshift: .redshift
        case .clickhouse: .clickHouse
        case .mssql: .mssql
        }
    }

    static func fromFfiEngineKind(_ engineKind: FfiEngineKind) -> AppEngineKind {
        switch engineKind {
        case .mySql: .mysql
        case .postgres: .postgres
        case .mariaDb: .mariadb
        case .sqlite: .sqlite
        case .duckDb: .duckdb
        case .libSql: .libsql
        case .cockroachDb: .cockroachdb
        case .redshift: .redshift
        case .clickHouse: .clickhouse
        case .mssql: .mssql
        }
    }

    static func toFfiEndpoint(_ endpoint: AppConnectionEndpoint) -> FfiConnectionEndpoint {
        switch endpoint {
        case let .tcp(host, port, username, tlsPolicy, sshPolicy, credentialRef):
            .tcp(
                host: host,
                port: port,
                username: username,
                tlsPolicy: toFfiTls(tlsPolicy),
                sshPolicy: EngineM4BridgeMapper.toFfiSshPolicy(sshPolicy),
                credentialRef: credentialRef
            )
        case let .localFile(filePath, openReadOnly, createIfMissing, enableForeignKeys, busyTimeoutMs):
            .localFile(
                filePath: filePath,
                openReadOnly: openReadOnly,
                createIfMissing: createIfMissing,
                enableForeignKeys: enableForeignKeys,
                busyTimeoutMs: busyTimeoutMs
            )
        case let .cloudHttp(endpointUrl, username, tlsPolicy, credentialRef, extraParams):
            .cloudHttp(
                endpointUrl: endpointUrl,
                username: username,
                tlsPolicy: toFfiTls(tlsPolicy),
                credentialRef: credentialRef,
                extraParams: extraParams
            )
        }
    }

    static func fromFfiEndpoint(_ endpoint: FfiConnectionEndpoint) -> AppConnectionEndpoint {
        switch endpoint {
        case let .tcp(host, port, username, tlsPolicy, sshPolicy, credentialRef):
            .tcp(
                host: host,
                port: port,
                username: username,
                tlsPolicy: EngineM2BridgeMapper.fromFfiTls(tlsPolicy),
                sshPolicy: EngineM4BridgeMapper.fromFfiSshPolicy(sshPolicy),
                credentialRef: credentialRef
            )
        case let .localFile(filePath, openReadOnly, createIfMissing, enableForeignKeys, busyTimeoutMs):
            .localFile(
                filePath: filePath,
                openReadOnly: openReadOnly,
                createIfMissing: createIfMissing,
                enableForeignKeys: enableForeignKeys,
                busyTimeoutMs: busyTimeoutMs
            )
        case let .cloudHttp(endpointUrl, username, tlsPolicy, credentialRef, extraParams):
            .cloudHttp(
                endpointUrl: endpointUrl,
                username: username,
                tlsPolicy: EngineM2BridgeMapper.fromFfiTls(tlsPolicy),
                credentialRef: credentialRef,
                extraParams: extraParams
            )
        }
    }

    static func fromFfiEndpointKind(_ kind: FfiEndpointKind) -> AppEndpointKind {
        switch kind {
        case .tcp: .tcp
        case .localFile: .localFile
        case .cloudHttp: .cloudHttp
        }
    }

    static func fromFfiEngineCategory(_ cat: FfiEngineCategory) -> AppEngineCategory {
        switch cat {
        case .relational: .relational
        case .embedded: .embedded
        case .analytical: .analytical
        }
    }

    static func fromFfiEngineCatalogEntry(_ entry: FfiEngineCatalogEntry) -> AppEngineCatalogEntry {
        AppEngineCatalogEntry(
            engineKind: fromFfiEngineKind(entry.engineKind),
            displayName: entry.displayName,
            shortLabel: entry.shortLabel,
            category: fromFfiEngineCategory(entry.category),
            supportedEndpoints: entry.supportedEndpoints.map(fromFfiEndpointKind),
            defaultEndpoint: fromFfiEndpointKind(entry.defaultEndpoint),
            defaultPort: entry.defaultPort,
            usesSchemaNamespace: entry.usesSchemaNamespace,
            defaultSchemaName: entry.defaultSchemaName,
            requiresReconnectOnDatabaseSwitch: entry.requiresReconnectOnDatabaseSwitch,
            supportsTimezonePolicy: entry.supportsTimezonePolicy,
            isAnalyticalReadOnlyFirst: entry.isAnalyticalReadOnlyFirst,
            targetServerBaseline: entry.targetServerBaseline,
            capabilitySummary: entry.capabilitySummary,
            searchAliases: entry.searchAliases,
            uriSchemes: entry.uriSchemes,
            isCompiledEnabled: entry.isCompiledEnabled,
            unavailableHint: entry.unavailableHint
        )
    }

    static func fromFfiParsedConnectionUri(_ parsed: FfiParsedConnectionUri) -> AppParsedConnectionUri {
        AppParsedConnectionUri(
            engineKind: fromFfiEngineKind(parsed.engineKind),
            endpoint: fromFfiEndpoint(parsed.endpoint),
            suggestedName: parsed.suggestedName,
            defaultDatabase: parsed.defaultDatabase,
            password: parsed.password
        )
    }
}
