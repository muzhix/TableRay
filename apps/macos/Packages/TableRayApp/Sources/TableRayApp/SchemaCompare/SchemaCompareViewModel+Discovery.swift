import Foundation

/// 3-tier metadata discovery (L1 open-workspace cache -> L2 short-lived profile Metadata probe -> L3 manual fallback)
/// for `SchemaCompareEndpointSheet`.
public extension SchemaCompareViewModel {
    var isSameEndpointPair: Bool {
        guard let dId = desiredConnectionId, let tId = targetConnectionId, dId == tId else {
            return false
        }
        let dDb = desiredDatabase.trimmingCharacters(in: .whitespacesAndNewlines)
        let tDb = targetDatabase.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !dDb.isEmpty, dDb == tDb else { return false }
        if desiredProfile?.engineKind == .postgres {
            let dSchema = desiredSchema.trimmingCharacters(in: .whitespacesAndNewlines)
            let tSchema = targetSchema.trimmingCharacters(in: .whitespacesAndNewlines)
            return dSchema == tSchema
        }
        return true
    }

    /// Merged table choices from desired & target endpoints for single-table scope selection.
    var mergedTableChoices: [SchemaCompareTableChoice] {
        let isPgWholeDb = desiredProfile?.engineKind == .postgres
            && desiredSchema.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && targetSchema.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty

        var desiredMap: [String: (schema: String?, table: String)] = [:]
        for obj in desiredDiscovery.tables {
            let schema = isPgWholeDb ? obj.identity.schema : nil
            let key = schema.map { "\($0).\(obj.identity.objectName)" } ?? obj.identity.objectName
            desiredMap[key] = (schema, obj.identity.objectName)
        }
        var targetMap: [String: (schema: String?, table: String)] = [:]
        for obj in targetDiscovery.tables {
            let schema = isPgWholeDb ? obj.identity.schema : nil
            let key = schema.map { "\($0).\(obj.identity.objectName)" } ?? obj.identity.objectName
            targetMap[key] = (schema, obj.identity.objectName)
        }

        let allKeys = Set(desiredMap.keys).union(targetMap.keys).sorted()
        return allKeys.compactMap { key in
            let inDesired = desiredMap[key] != nil
            let inTarget = targetMap[key] != nil
            guard let entry = desiredMap[key] ?? targetMap[key] else { return nil }
            let presence = switch (inDesired, inTarget) {
            case (true, true): "双端共有"
            case (true, false): "仅源端"
            case (false, true): "仅目标端"
            case (false, false): ""
            }
            return SchemaCompareTableChoice(
                id: key,
                schemaName: entry.schema,
                tableName: entry.table,
                presenceLabel: presence
            )
        }
    }

    /// Updates the selected connection for one side, unconditionally resetting stale database/schema values
    /// to prevent cross-environment database name leakage, then starts metadata discovery.
    func selectEndpointConnection(isTarget: Bool, connectionId: String?) {
        let profile = profiles.first { $0.connectionId == connectionId }
        if isTarget {
            targetConnectionId = connectionId
            targetDatabase = profile?.defaultDatabase ?? ""
            targetSchema = profile?.engineKind == .postgres ? "public" : ""
            targetDiscovery.resetForConnectionChange()
        } else {
            desiredConnectionId = connectionId
            desiredDatabase = profile?.defaultDatabase ?? ""
            desiredSchema = profile?.engineKind == .postgres ? "public" : ""
            desiredDiscovery.resetForConnectionChange()
        }
        Task { await refreshEndpointDiscovery(isTarget: isTarget, forceNetwork: false) }
    }

    /// Swaps desired <-> target endpoint fields and cached discovery lists directly inside the config sheet.
    func swapEndpointSheetConfiguration() {
        swap(&desiredConnectionId, &targetConnectionId)
        swap(&desiredDatabase, &targetDatabase)
        swap(&desiredSchema, &targetSchema)
        swap(&desiredDiscovery, &targetDiscovery)
    }

    /// Triggers L1 cache + L2 live Metadata discovery for databases, schemas (PG), and tables of one side.
    func refreshEndpointDiscovery(isTarget: Bool, forceNetwork: Bool = false) async {
        guard let profile = endpointProfile(isTarget: isTarget) else { return }

        await loadDatabasesForSide(profile: profile, isTarget: isTarget, forceNetwork: forceNetwork)
        let currentDb = (isTarget ? targetDatabase : desiredDatabase)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !currentDb.isEmpty else { return }

        if profile.engineKind == .postgres {
            await loadSchemasForSide(
                profile: profile,
                database: currentDb,
                isTarget: isTarget,
                forceNetwork: forceNetwork
            )
        }
        await loadTablesForSide(
            profile: profile,
            database: currentDb,
            isTarget: isTarget,
            forceNetwork: forceNetwork
        )
    }

    /// Refreshes schemas (PG) and tables when the user picks a different database on one side.
    func handleEndpointDatabaseChanged(isTarget: Bool) async {
        if isTarget {
            targetDiscovery.resetForDatabaseChange()
        } else {
            desiredDiscovery.resetForDatabaseChange()
        }
        guard let profile = endpointProfile(isTarget: isTarget) else { return }
        let database = (isTarget ? targetDatabase : desiredDatabase)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !database.isEmpty else { return }
        if profile.engineKind == .postgres {
            await loadSchemasForSide(profile: profile, database: database, isTarget: isTarget, forceNetwork: false)
        }
        await loadTablesForSide(profile: profile, database: database, isTarget: isTarget, forceNetwork: false)
    }

    /// Refreshes table list when the user changes PG schema on one side.
    func handleEndpointSchemaChanged(isTarget: Bool) async {
        guard let profile = endpointProfile(isTarget: isTarget) else { return }
        let database = (isTarget ? targetDatabase : desiredDatabase)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !database.isEmpty else { return }
        updateDiscovery(isTarget: isTarget) {
            $0.loadedKeyForTables = nil
            $0.tables = []
        }
        await loadTablesForSide(profile: profile, database: database, isTarget: isTarget, forceNetwork: false)
    }
}

private extension SchemaCompareViewModel {
    func endpointProfile(isTarget: Bool) -> AppConnectionProfile? {
        isTarget ? targetProfile : desiredProfile
    }

    func resolveSecretsSilently(for profile: AppConnectionProfile) -> (db: String, ssh: String?)? {
        let dbSecret: String? = if let typed = transientDbPasswords[profile.connectionId] {
            typed
        } else if let ref = profile.credentialRef, !ref.isEmpty {
            try? keychain.loadSecret(forAccount: ref)
        } else {
            ""
        }

        let requiresSsh = profile.sshPolicy.credentialRef != nil
        var sshSecret: String?
        if let typedSsh = transientSshPasswords[profile.connectionId] {
            sshSecret = typedSsh
        } else if let sshRef = profile.sshPolicy.credentialRef, !sshRef.isEmpty {
            sshSecret = try? keychain.loadSecret(forAccount: sshRef)
        }

        if let dbSecret, !requiresSsh || sshSecret != nil {
            return (dbSecret, sshSecret)
        }
        return nil
    }

    func cachedWorkspaceController(for connectionId: String) -> ConnectedWorkspaceController? {
        AppRuntime.shared.openWorkspaces.values
            .first { $0.connectionId == connectionId }?
            .controller
    }

    func updateDiscovery(isTarget: Bool, _ mutate: (inout SchemaCompareEndpointDiscoveryState) -> Void) {
        if isTarget {
            mutate(&targetDiscovery)
        } else {
            mutate(&desiredDiscovery)
        }
    }

    func tryApplyCachedDatabases(profile: AppConnectionProfile, isTarget: Bool) -> Bool {
        guard let workspace = cachedWorkspaceController(for: profile.connectionId),
              !workspace.discoveredDatabases.isEmpty
        else { return false }
        updateDiscovery(isTarget: isTarget) {
            $0.loadedConnectionId = profile.connectionId
            $0.databases = workspace.discoveredDatabases
            $0.needsPassword = false
            $0.errorMessage = nil
        }
        autoSelectDefaultDatabaseIfEmpty(isTarget: isTarget)
        return true
    }

    func loadDatabasesForSide(
        profile: AppConnectionProfile,
        isTarget: Bool,
        forceNetwork: Bool
    ) async {
        let state = isTarget ? targetDiscovery : desiredDiscovery
        if !forceNetwork, state.loadedConnectionId == profile.connectionId, !state.databases.isEmpty {
            return
        }
        if !forceNetwork, tryApplyCachedDatabases(profile: profile, isTarget: isTarget) {
            return
        }
        guard let secrets = resolveSecretsSilently(for: profile) else {
            updateDiscovery(isTarget: isTarget) {
                $0.loadedConnectionId = profile.connectionId
                $0.needsPassword = true
                $0.isLoadingDatabases = false
            }
            return
        }

        updateDiscovery(isTarget: isTarget) {
            $0.isLoadingDatabases = true
            $0.needsPassword = false
            $0.errorMessage = nil
        }

        do {
            let dbs = try await engine.listProfileDatabases(
                connectionId: profile.connectionId,
                passwordOrToken: secrets.db,
                sshPassword: secrets.ssh
            )
            guard (isTarget ? targetConnectionId : desiredConnectionId) == profile.connectionId else { return }
            updateDiscovery(isTarget: isTarget) {
                $0.loadedConnectionId = profile.connectionId
                $0.databases = dbs
                $0.isLoadingDatabases = false
                $0.needsPassword = false
                $0.errorMessage = nil
            }
            autoSelectDefaultDatabaseIfEmpty(isTarget: isTarget)
        } catch {
            guard (isTarget ? targetConnectionId : desiredConnectionId) == profile.connectionId else { return }
            updateDiscovery(isTarget: isTarget) {
                $0.isLoadingDatabases = false
                $0.errorMessage = error.localizedDescription
            }
        }
    }

    func autoSelectDefaultDatabaseIfEmpty(isTarget: Bool) {
        let state = isTarget ? targetDiscovery : desiredDiscovery
        let current = (isTarget ? targetDatabase : desiredDatabase)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard current.isEmpty, let firstDb = state.selectableDatabases.first?.name else { return }
        if isTarget {
            targetDatabase = firstDb
        } else {
            desiredDatabase = firstDb
        }
    }

    func loadSchemasForSide(
        profile: AppConnectionProfile,
        database: String,
        isTarget: Bool,
        forceNetwork: Bool
    ) async {
        let state = isTarget ? targetDiscovery : desiredDiscovery
        if !forceNetwork, state.loadedDatabaseForSchemas == database, !state.schemas.isEmpty {
            return
        }
        guard let secrets = resolveSecretsSilently(for: profile) else {
            updateDiscovery(isTarget: isTarget) { $0.needsPassword = true }
            return
        }
        updateDiscovery(isTarget: isTarget) { $0.isLoadingSchemas = true }
        do {
            let schemas = try await engine.listProfileSchemas(
                connectionId: profile.connectionId,
                database: database,
                passwordOrToken: secrets.db,
                sshPassword: secrets.ssh
            )
            guard (isTarget ? targetConnectionId : desiredConnectionId) == profile.connectionId else { return }
            updateDiscovery(isTarget: isTarget) {
                $0.loadedDatabaseForSchemas = database
                $0.schemas = schemas
                $0.isLoadingSchemas = false
            }
        } catch {
            guard (isTarget ? targetConnectionId : desiredConnectionId) == profile.connectionId else { return }
            updateDiscovery(isTarget: isTarget) {
                $0.isLoadingSchemas = false
                $0.errorMessage = error.localizedDescription
            }
        }
    }

    func loadTablesForSide(
        profile: AppConnectionProfile,
        database: String,
        isTarget: Bool,
        forceNetwork: Bool
    ) async {
        let rawSchema = (isTarget ? targetSchema : desiredSchema)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let schemaOpt: String? = (profile.engineKind == .postgres && !rawSchema.isEmpty) ? rawSchema : nil
        let cacheKey = "\(profile.connectionId)::\(database)::\(schemaOpt ?? "*")"

        let state = isTarget ? targetDiscovery : desiredDiscovery
        if !forceNetwork, state.loadedKeyForTables == cacheKey, !state.tables.isEmpty {
            return
        }

        if !forceNetwork, let workspace = cachedWorkspaceController(for: profile.connectionId) {
            let cached = workspace.loadedObjectsCatalog.filter { obj in
                obj.identity.objectType == .table
                    && obj.identity.database == database
                    && (schemaOpt == nil || obj.identity.schema == schemaOpt)
            }
            if !cached.isEmpty {
                updateDiscovery(isTarget: isTarget) {
                    $0.loadedKeyForTables = cacheKey
                    $0.tables = cached
                }
                return
            }
        }

        guard let secrets = resolveSecretsSilently(for: profile) else { return }
        updateDiscovery(isTarget: isTarget) { $0.isLoadingTables = true }
        do {
            let tables = try await engine.listProfileTables(
                connectionId: profile.connectionId,
                database: database,
                schema: schemaOpt,
                passwordOrToken: secrets.db,
                sshPassword: secrets.ssh
            )
            guard (isTarget ? targetConnectionId : desiredConnectionId) == profile.connectionId else { return }
            updateDiscovery(isTarget: isTarget) {
                $0.loadedKeyForTables = cacheKey
                $0.tables = tables
                $0.isLoadingTables = false
            }
        } catch {
            guard (isTarget ? targetConnectionId : desiredConnectionId) == profile.connectionId else { return }
            updateDiscovery(isTarget: isTarget) { $0.isLoadingTables = false }
        }
    }
}
