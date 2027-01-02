import AppKit
import Foundation
import UniformTypeIdentifiers

/// Object Browser table/database/schema export & quick SQL dump helpers (`ADR-0013`).
public extension ConnectedWorkspaceController {
    func openExportSheet(forTable summary: AppObjectSummary) {
        let browseSpec = AppBrowseSpec(
            target: summary.identity,
            filters: [],
            sorts: [],
            pageSize: 500,
            pageOffset: 0
        )
        let label = formatExportObjectLabel(summary.identity)
        activeExportPresentation = ActiveExportPresentation(
            tabId: "object:\(summary.id)",
            targetLabel: label,
            engineKind: profile.engineKind,
            isTableTab: true,
            sourceIdentity: summary.identity,
            selectionColumns: [],
            selectionRows: [],
            selectionUnloadedLocators: [],
            loadedColumns: [],
            loadedRows: [],
            isLoadedTruncated: false,
            fullBrowseSpec: browseSpec,
            fullConfirmedSql: nil,
            databaseName: summary.identity.database,
            schemaName: summary.identity.schema,
            multiTables: [],
            initialFormatIsSql: false
        )
    }

    func openMultiTableExportSheetForActiveDatabase() async {
        guard let database = resolvedActiveExportDatabase() else {
            statusMessage = "请先选择或连接到目标数据库。"
            return
        }
        await openMultiTableExportSheet(database: database, schema: nil)
    }

    func quickDumpActiveDatabaseSql(content: AppSqlDumpContent) async {
        guard let database = resolvedActiveExportDatabase() else {
            statusMessage = "请先选择或连接到目标数据库。"
            return
        }
        await quickDumpContainerSql(database: database, schema: nil, content: content)
    }

    func openMultiTableExportSheet(database: String, schema: String?) async {
        let tables = await resolveTablesInContainer(database: database, schema: schema)
        guard !tables.isEmpty else {
            statusMessage = "当前范围内没有可导出的表对象。"
            return
        }
        let label = schema.map { "\(database).\($0)" } ?? database
        activeExportPresentation = ActiveExportPresentation(
            tabId: "multi:\(label)",
            targetLabel: label,
            engineKind: profile.engineKind,
            isTableTab: true,
            sourceIdentity: nil,
            selectionColumns: [],
            selectionRows: [],
            selectionUnloadedLocators: [],
            loadedColumns: [],
            loadedRows: [],
            isLoadedTruncated: false,
            fullBrowseSpec: nil,
            fullConfirmedSql: nil,
            databaseName: database,
            schemaName: schema,
            multiTables: tables,
            initialFormatIsSql: true
        )
    }

    /// Quick SQL dump from Object Browser right-click (`Structure Only` / `Structure And Data`).
    func quickDumpTableSql(summary: AppObjectSummary, content: AppSqlDumpContent) {
        let label = formatExportObjectLabel(summary.identity)
        guard let url = presentSqlSavePanel(defaultBaseName: label, content: content) else { return }
        let browseSpec = AppBrowseSpec(
            target: summary.identity,
            filters: [],
            sorts: [],
            pageSize: 500,
            pageOffset: 0
        )
        let scope: AppExportScope = .fullTableBrowse(
            connectionId: profile.connectionId,
            configRevision: profile.configRevision,
            browseSpec: browseSpec,
            selectedColumns: nil,
            consistentSnapshot: content != .structureOnly
        )
        let opts = AppSqlExportOptions(engineKind: profile.engineKind, content: content)
        let spec = AppExportSpec(scope: scope, format: .sqlScript(options: opts), targetLabel: label)
        runExportTaskInBackground(spec: spec, destinationURL: url, needsCred: true)
    }

    func quickDumpContainerSql(database: String, schema: String?, content: AppSqlDumpContent) async {
        let tables = await resolveTablesInContainer(database: database, schema: schema)
        guard !tables.isEmpty else {
            statusMessage = "当前范围内没有可转储的表对象。"
            return
        }
        let label = schema.map { "\(database).\($0)" } ?? database
        guard let url = presentSqlSavePanel(defaultBaseName: label, content: content) else { return }
        let items = tables.map { AppTableExportItem(target: $0) }
        let scope: AppExportScope = .multiTable(
            connectionId: profile.connectionId,
            configRevision: profile.configRevision,
            tables: items,
            consistentSnapshot: content != .structureOnly,
            continueOnTableError: false
        )
        let opts = AppSqlExportOptions(engineKind: profile.engineKind, content: content)
        let spec = AppExportSpec(scope: scope, format: .sqlScript(options: opts), targetLabel: label)
        runExportTaskInBackground(spec: spec, destinationURL: url, needsCred: true)
    }

    private func resolvedActiveExportDatabase() -> String? {
        if let active = activeDatabaseName, !active.isEmpty {
            return active
        }
        if let fallback = profile.defaultDatabase, !fallback.isEmpty {
            return fallback
        }
        return nil
    }

    private func resolveTablesInContainer(database: String, schema: String?) async -> [AppObjectIdentity] {
        let cached = loadedObjectsCatalog.filter { obj in
            obj.identity.objectType == .table
                && obj.isAccessible
                && obj.identity.database == database
                && (schema == nil || obj.identity.schema == schema)
        }
        if profile.engineKind.usesSchemaNamespace, schema == nil {
            if let fetched = await fetchAllPostgresDatabaseTables(database: database), !fetched.isEmpty {
                return fetched
            }
            return sortedTableIdentities(cached.map(\.identity))
        }
        if !cached.isEmpty {
            return sortedTableIdentities(cached.map(\.identity))
        }
        guard let sessionId = metadataSessionId else { return [] }
        let objects: [AppObjectSummary]
        do {
            objects = try await engine.listObjects(
                sessionId: sessionId,
                connectionId: profile.connectionId,
                configRevision: profile.configRevision,
                database: database,
                schema: schema
            )
        } catch {
            return []
        }
        return sortedTableIdentities(
            objects
                .filter { $0.identity.objectType == .table && $0.isAccessible }
                .map(\.identity)
        )
    }

    private func fetchAllPostgresDatabaseTables(database: String) async -> [AppObjectIdentity]? {
        guard let sessionId = metadataSessionId,
              let schemas = try? await engine.listSchemas(sessionId: sessionId, database: database)
        else {
            return nil
        }
        var collected: [AppObjectIdentity] = []
        for entry in schemas where !entry.isSystem {
            guard let objects = try? await engine.listObjects(
                sessionId: sessionId,
                connectionId: profile.connectionId,
                configRevision: profile.configRevision,
                database: database,
                schema: entry.name
            ) else { continue }
            collected.append(
                contentsOf: objects
                    .filter { $0.identity.objectType == .table && $0.isAccessible }
                    .map(\.identity)
            )
        }
        return sortedTableIdentities(collected)
    }

    private func sortedTableIdentities(_ items: [AppObjectIdentity]) -> [AppObjectIdentity] {
        items.sorted { lhs, rhs in
            let leftSchema = lhs.schema ?? ""
            let rightSchema = rhs.schema ?? ""
            if leftSchema != rightSchema {
                return leftSchema < rightSchema
            }
            return lhs.objectName < rhs.objectName
        }
    }

    private func presentSqlSavePanel(defaultBaseName: String, content: AppSqlDumpContent) -> URL? {
        let panel = NSSavePanel()
        panel.canCreateDirectories = true
        let suffix = content == .structureOnly ? "_schema" : ""
        let sanitized = defaultBaseName
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: ":", with: "_")
            .replacingOccurrences(of: " ", with: "_")
        panel.nameFieldStringValue = "\(sanitized)\(suffix).sql"
        if let sqlType = UTType(filenameExtension: "sql") {
            panel.allowedContentTypes = [sqlType, .plainText]
        }
        guard panel.runModal() == .OK else { return nil }
        return panel.url
    }
}
