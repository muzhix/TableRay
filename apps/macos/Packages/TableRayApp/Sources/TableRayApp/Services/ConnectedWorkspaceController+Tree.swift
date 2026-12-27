import Foundation

/// Active-database focused object-tree construction and lazy multi-DB / PG-schema expansion
/// (`docs/workspace-ui-redesign.md §4.3`).
public extension ConnectedWorkspaceController {
    func loadLazyRootTree() async {
        guard let metaId = metadataSessionId else { return }
        do {
            let databases = try await engine.listDatabases(sessionId: metaId)
            discoveredDatabases = databases
            if activeDatabaseName == nil {
                activeDatabaseName = resolveInitialActiveDatabase(from: databases)
            }
            if let focusedDb = activeDatabaseName {
                await loadFocusedDatabaseTree(database: focusedDb, allDatabases: databases, sessionId: metaId)
            } else {
                activeDatabaseCachedObjects = []
                activeDatabaseObjectCount = 0
                treeRoots = buildFallbackDatabaseListRoots(databases)
            }
        } catch {
            statusMessage = error.localizedDescription
        }
    }

    func selectActiveDatabase(_ database: String) async {
        activeDatabaseName = database
        await loadLazyRootTree()
    }

    func rebuildFocusedTreeFromCache() {
        guard let focusedDb = activeDatabaseName, profile.dialect == .mysql84 else { return }
        let grouped = makeTypeGroupedSections(for: activeDatabaseCachedObjects, database: focusedDb)
        let others = makeOtherDatabasesSection(excluding: focusedDb, from: discoveredDatabases)
        treeRoots = grouped + (others.map { [$0] } ?? [])
    }

    func expandTreeNode(_ node: ObjectTreeNode) async {
        guard let metaId = metadataSessionId else { return }
        switch node.kind {
        case let .database(dbEntry):
            await expandDatabaseNode(node, database: dbEntry.name, sessionId: metaId)
        case let .schema(database, schemaEntry):
            await expandSchemaNode(node, database: database, schema: schemaEntry.name, sessionId: metaId)
        case .section, .object, .placeholder:
            break
        }
        treeRoots = Array(treeRoots)
    }

    func resolveInitialActiveDatabase(from databases: [AppDatabaseEntry]) -> String? {
        if let defDb = profile.defaultDatabase, !defDb.isEmpty {
            let hasDefault = databases.contains { $0.name == defDb && $0.accessible }
            if hasDefault {
                return defDb
            }
        }
        if let firstUser = databases.first(where: { !$0.isSystem && $0.accessible }) {
            return firstUser.name
        }
        return databases.first(where: \.accessible)?.name
    }
}

private extension ConnectedWorkspaceController {
    func loadFocusedDatabaseTree(
        database: String,
        allDatabases: [AppDatabaseEntry],
        sessionId: UInt64
    ) async {
        if profile.dialect == .postgres17 {
            await loadFocusedPostgresTree(database: database, allDatabases: allDatabases, sessionId: sessionId)
        } else {
            await loadFocusedMySqlTree(database: database, allDatabases: allDatabases, sessionId: sessionId)
        }
    }

    func loadFocusedMySqlTree(
        database: String,
        allDatabases: [AppDatabaseEntry],
        sessionId: UInt64
    ) async {
        do {
            let objects = try await engine.listObjects(
                sessionId: sessionId,
                connectionId: profile.connectionId,
                configRevision: profile.configRevision,
                database: database,
                schema: nil
            )
            activeDatabaseCachedObjects = objects
            activeDatabaseObjectCount = objects.count
            mergeIntoLoadedCatalog(objects)
            let grouped = makeTypeGroupedSections(for: objects, database: database)
            let others = makeOtherDatabasesSection(excluding: database, from: allDatabases)
            treeRoots = grouped + (others.map { [$0] } ?? [])
        } catch {
            activeDatabaseCachedObjects = []
            activeDatabaseObjectCount = 0
            let errNode = ObjectTreeNode(
                id: "err:\(database)",
                kind: .placeholder("无权限或加载失败"),
                isLoaded: true
            )
            let others = makeOtherDatabasesSection(excluding: database, from: allDatabases)
            treeRoots = [errNode] + (others.map { [$0] } ?? [])
            statusMessage = error.localizedDescription
        }
    }

    func loadFocusedPostgresTree(
        database: String,
        allDatabases: [AppDatabaseEntry],
        sessionId: UInt64
    ) async {
        do {
            let schemas = try await engine.listSchemas(sessionId: sessionId, database: database)
            let userSchemas = schemas.filter { !$0.isSystem }
            let schemaNodes = userSchemas.map { schema in
                ObjectTreeNode(
                    id: "schema:\(database):\(schema.name)",
                    kind: .schema(database: database, entry: schema),
                    children: [
                        ObjectTreeNode(id: "ph:\(database):\(schema.name)", kind: .placeholder("展开以加载对象…")),
                    ],
                    isLoaded: false
                )
            }
            activeDatabaseObjectCount = 0
            if let defNode = schemaNodes.first(where: {
                if case let .schema(_, entry) = $0.kind { return entry.isDefault }
                return false
            }) {
                await expandSchemaNode(defNode, database: database, schema: "public", sessionId: sessionId)
            }
            let others = makeOtherDatabasesSection(excluding: database, from: allDatabases)
            treeRoots = schemaNodes + (others.map { [$0] } ?? [])
        } catch {
            treeRoots = [ObjectTreeNode(id: "err:\(database)", kind: .placeholder("无权限或加载失败"), isLoaded: true)]
            statusMessage = error.localizedDescription
        }
    }

    func makeTypeGroupedSections(for objects: [AppObjectSummary], database: String) -> [ObjectTreeNode] {
        let tables = objects.filter { $0.identity.objectType == .table }
        let views = objects.filter { $0.identity.objectType == .view }
        var sections: [ObjectTreeNode] = [
            ObjectTreeNode(
                id: "sec:tables:\(database)",
                kind: .section(title: "表 (\(tables.count))", autoExpand: true),
                children: makeObjectNodes(tables),
                isLoaded: true
            ),
        ]
        if !showOnlyTablesInSidebar, !views.isEmpty {
            sections.append(
                ObjectTreeNode(
                    id: "sec:views:\(database)",
                    kind: .section(title: "视图 (\(views.count))", autoExpand: true),
                    children: makeObjectNodes(views),
                    isLoaded: true
                )
            )
        }
        return sections
    }

    func makeOtherDatabasesSection(
        excluding focusedDb: String,
        from databases: [AppDatabaseEntry]
    ) -> ObjectTreeNode? {
        let others = databases.filter { $0.name != focusedDb }
        guard !others.isEmpty else { return nil }
        let sorted = others.filter { !$0.isSystem } + others.filter(\.isSystem)
        let dbNodes = sorted.map { dbEntry in
            ObjectTreeNode(
                id: "db:\(dbEntry.name)",
                kind: .database(dbEntry),
                children: [ObjectTreeNode(id: "ph:\(dbEntry.name)", kind: .placeholder("展开以延迟加载…"))],
                isLoaded: false
            )
        }
        return ObjectTreeNode(
            id: "sec:other-dbs:\(focusedDb)",
            kind: .section(title: "其他数据库 (\(others.count))", autoExpand: false),
            children: dbNodes,
            isLoaded: true
        )
    }

    func buildFallbackDatabaseListRoots(_ databases: [AppDatabaseEntry]) -> [ObjectTreeNode] {
        let dbNodes = databases.map { dbEntry in
            ObjectTreeNode(
                id: "db:\(dbEntry.name)",
                kind: .database(dbEntry),
                children: [ObjectTreeNode(id: "ph:\(dbEntry.name)", kind: .placeholder("展开以延迟加载…"))],
                isLoaded: false
            )
        }
        return [
            ObjectTreeNode(
                id: "sec:databases",
                kind: .section(title: "数据库（按需展开）", autoExpand: true),
                children: dbNodes,
                isLoaded: true
            ),
        ]
    }

    func expandDatabaseNode(_ node: ObjectTreeNode, database: String, sessionId: UInt64) async {
        do {
            if profile.dialect == .postgres17 {
                let schemas = try await engine.listSchemas(sessionId: sessionId, database: database)
                let userSchemas = schemas.filter { !$0.isSystem }
                let schemaNodes = userSchemas.map { schema in
                    ObjectTreeNode(
                        id: "schema:\(database):\(schema.name)",
                        kind: .schema(database: database, entry: schema),
                        children: [
                            ObjectTreeNode(id: "ph:\(database):\(schema.name)", kind: .placeholder("展开以加载对象…")),
                        ],
                        isLoaded: false
                    )
                }
                node.children = schemaNodes
                node.isLoaded = true
                if let defNode = schemaNodes.first(where: {
                    if case let .schema(_, entry) = $0.kind { return entry.isDefault }
                    return false
                }) {
                    await expandSchemaNode(defNode, database: database, schema: "public", sessionId: sessionId)
                }
            } else {
                let objects = try await engine.listObjects(
                    sessionId: sessionId,
                    connectionId: profile.connectionId,
                    configRevision: profile.configRevision,
                    database: database,
                    schema: nil
                )
                mergeIntoLoadedCatalog(objects)
                node.children = makeObjectNodes(objects)
                node.isLoaded = true
            }
        } catch {
            node.children = [ObjectTreeNode(id: "err:\(database)", kind: .placeholder("无权限或加载失败"))]
            node.isLoaded = true
            statusMessage = error.localizedDescription
        }
    }

    func expandSchemaNode(
        _ node: ObjectTreeNode,
        database: String,
        schema: String,
        sessionId: UInt64
    ) async {
        do {
            let objects = try await engine.listObjects(
                sessionId: sessionId,
                connectionId: profile.connectionId,
                configRevision: profile.configRevision,
                database: database,
                schema: schema
            )
            mergeIntoLoadedCatalog(objects)
            if database == activeDatabaseName {
                activeDatabaseObjectCount += objects.count
            }
            node.children = makeObjectNodes(objects)
            node.isLoaded = true
        } catch {
            node.children = [ObjectTreeNode(id: "err:\(database):\(schema)", kind: .placeholder("无权限或加载失败"))]
            node.isLoaded = true
            statusMessage = error.localizedDescription
        }
    }

    func mergeIntoLoadedCatalog(_ objects: [AppObjectSummary]) {
        var byId = Dictionary(uniqueKeysWithValues: loadedObjectsCatalog.map { ($0.id, $0) })
        for obj in objects {
            byId[obj.id] = obj
        }
        loadedObjectsCatalog = byId.values.sorted { $0.identity.objectName < $1.identity.objectName }
    }

    func makeObjectNodes(_ objects: [AppObjectSummary]) -> [ObjectTreeNode] {
        if objects.isEmpty {
            return [ObjectTreeNode(id: "empty:\(UUID().uuidString)", kind: .placeholder("无对象"))]
        }
        return objects.map { ObjectTreeNode(id: "obj:\($0.id)", kind: .object($0), isLoaded: true) }
    }
}
