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
                await loadFocusedDatabaseTree(database: focusedDb, sessionId: metaId)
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
        guard let focusedDb = activeDatabaseName, !profile.engineKind.usesSchemaNamespace else { return }
        treeRoots = makeTypeGroupedSections(for: activeDatabaseCachedObjects, database: focusedDb)
    }

    func expandTreeNode(_ node: ObjectTreeNode) async {
        guard let metaId = metadataSessionId else { return }
        switch node.kind {
        case let .database(dbEntry):
            await expandDatabaseNode(node, database: dbEntry.name, sessionId: metaId)
        case let .schema(database, schemaEntry):
            await expandSchemaNode(node, database: database, schema: schemaEntry.name, sessionId: metaId)
        case let .section(_, _, containerDatabase):
            if let database = containerDatabase {
                await loadFocusedDatabaseTree(database: database, sessionId: metaId)
                return
            }
        case .object, .placeholder:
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
        sessionId: UInt64
    ) async {
        if profile.engineKind.usesSchemaNamespace {
            await loadFocusedPostgresTree(database: database, sessionId: sessionId)
        } else {
            await loadFocusedMySqlTree(database: database, sessionId: sessionId)
        }
    }

    func loadFocusedMySqlTree(
        database: String,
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
            treeRoots = makeTypeGroupedSections(for: objects, database: database)
        } catch {
            activeDatabaseCachedObjects = []
            activeDatabaseObjectCount = 0
            treeRoots = [
                ObjectTreeNode(
                    id: "err:\(database)",
                    kind: .placeholder("无权限或加载失败"),
                    isLoaded: true
                ),
            ]
            statusMessage = error.localizedDescription
        }
    }

    func loadFocusedPostgresTree(
        database: String,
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
            if let (defNode, defEntry) = defaultSchemaNode(in: schemaNodes) {
                await expandSchemaNode(defNode, database: database, schema: defEntry.name, sessionId: sessionId)
            }
            treeRoots = schemaNodes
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
                kind: .section(title: "表 (\(tables.count))", autoExpand: true, containerDatabase: database),
                children: makeObjectNodes(tables),
                isLoaded: true
            ),
        ]
        if !showOnlyTablesInSidebar, !views.isEmpty {
            sections.append(
                ObjectTreeNode(
                    id: "sec:views:\(database)",
                    kind: .section(title: "视图 (\(views.count))", autoExpand: true, containerDatabase: database),
                    children: makeObjectNodes(views),
                    isLoaded: true
                )
            )
        }
        return sections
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
            if profile.engineKind.usesSchemaNamespace {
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
                if let (defNode, defEntry) = defaultSchemaNode(in: schemaNodes) {
                    await expandSchemaNode(defNode, database: database, schema: defEntry.name, sessionId: sessionId)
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
            let previousObjectCount = (node.children ?? []).reduce(into: 0) { count, child in
                if case .object = child.kind { count += 1 }
            }
            if database == activeDatabaseName {
                activeDatabaseObjectCount = max(0, activeDatabaseObjectCount - previousObjectCount) + objects.count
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

    func defaultSchemaNode(in schemaNodes: [ObjectTreeNode]) -> (ObjectTreeNode, AppSchemaNamespaceEntry)? {
        let preferred = schemaNodes.first(where: {
            if case let .schema(_, entry) = $0.kind { return entry.isDefault }
            return false
        }) ?? schemaNodes.first
        guard let node = preferred, case let .schema(_, entry) = node.kind else {
            return nil
        }
        return (node, entry)
    }

    func makeObjectNodes(_ objects: [AppObjectSummary]) -> [ObjectTreeNode] {
        if objects.isEmpty {
            return [ObjectTreeNode(id: "empty:\(UUID().uuidString)", kind: .placeholder("无对象"))]
        }
        return objects.map { ObjectTreeNode(id: "obj:\($0.id)", kind: .object($0), isLoaded: true) }
    }
}
