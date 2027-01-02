import AppKit
import Foundation
import UniformTypeIdentifiers

/// SQL tab execution, explicit transaction commit/rollback, local `.sql` save, close protection,
/// and verification-item / menu-bar state synchronization for `ConnectedWorkspaceController`.
public extension ConnectedWorkspaceController {
    func openNewSqlTab(database: String? = nil, schema: String? = nil, initialSql: String = "") async {
        guard !isClosing else { return }
        sqlCounter += 1
        let targetDb = database ?? activeDatabaseName ?? profile.defaultDatabase ?? ""
        var sqlTab = SqlTabDocumentState(
            title: "查询 \(sqlCounter)",
            databaseName: targetDb,
            searchPath: schema,
            initialSql: initialSql
        )
        do {
            let handle = try await engine.openSession(
                makeConnectRequest(purpose: .query, databaseOverride: targetDb.isEmpty ? nil : targetDb)
            )
            if isClosing {
                _ = try? await engine.closeSession(sessionId: handle.sessionId)
                return
            }
            sqlTab.sessionId = handle.sessionId
        } catch {
            sqlTab.statusMessage = error.localizedDescription
        }
        guard !isClosing else { return }
        _ = tabRegistry.appendSqlTab(sqlTab)
    }

    /// Presents `NSOpenPanel` to load a local `.sql` file into an isolated SQL tab (`⌘O`).
    func openLocalSqlFile() async {
        let panel = NSOpenPanel()
        panel.title = "打开本地 SQL 文件"
        panel.prompt = "打开"
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        var contentTypes: [UTType] = [.plainText]
        if let sqlType = UTType(filenameExtension: "sql") {
            contentTypes.insert(sqlType, at: 0)
        }
        panel.allowedContentTypes = contentTypes

        guard panel.runModal() == .OK, let url = panel.url else { return }
        _ = await openSqlTabFromLocalFile(url: url)
    }

    /// Loads a local `.sql` file into a SQL tab (or focuses the existing tab if already open).
    @discardableResult
    func openSqlTabFromLocalFile(url: URL) async -> String? {
        let standardized = url.standardizedFileURL
        if let existing = sqlTabs.first(where: { $0.fileURL?.standardizedFileURL == standardized }) {
            let tabId = "sql:\(existing.id.uuidString)"
            tabRegistry.selectTab(id: tabId)
            return tabId
        }

        let content: String
        do {
            content = try String(contentsOf: url, encoding: .utf8)
        } catch {
            statusMessage = "打开本地 SQL 文件失败：\(error.localizedDescription)"
            return nil
        }

        let targetDb = activeDatabaseName ?? profile.defaultDatabase ?? ""
        var sqlTab = SqlTabDocumentState(
            title: url.lastPathComponent,
            databaseName: targetDb,
            initialSql: content,
            fileURL: url
        )
        do {
            let handle = try await engine.openSession(
                makeConnectRequest(purpose: .query, databaseOverride: targetDb.isEmpty ? nil : targetDb)
            )
            if isClosing {
                _ = try? await engine.closeSession(sessionId: handle.sessionId)
                return nil
            }
            sqlTab.sessionId = handle.sessionId
        } catch {
            sqlTab.statusMessage = error.localizedDescription
        }
        guard !isClosing else { return nil }
        let tabId = tabRegistry.appendSqlTab(sqlTab)
        recordRecentFile(url: standardized)
        return tabId
    }

    func runSqlTab(tabId: String, explicitScope: AppExecScope? = nil) async {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .sql(state) = item,
              let sessionId = state.sessionId
        else { return }

        let scope = explicitScope ?? resolveExecScope(text: state.sqlText, selectionUTF16: state.selectionUTF16Range)
        tabRegistry.updateSqlTab(id: tabId) { $0.isRunning = true }
        StatusBarController.shared.updateActivity(
            hasRunningWork: true,
            hasPendingVerification: !openVerifications.isEmpty
        )

        do {
            let report = try await engine.executeSqlMulti(
                sessionId: sessionId,
                engineKind: profile.engineKind,
                fullSql: state.sqlText,
                scope: scope,
                rowCap: 10000
            )
            tabRegistry.updateSqlTab(id: tabId) { tab in
                tab.isRunning = false
                tab.lastReport = report
                tab.showingScriptReport = false
                tab.activeResultSetIndex = 0
                tab.selectedResultRowIndex = report.resultSets.first?.rows.isEmpty == false ? 0 : nil
                tab.selectedResultColumnIndex = 0
                tab.isResultPaneExpanded = true
                tab.transactionState = report.transactionState
                if let dbName = report.currentDatabase, !dbName.isEmpty {
                    tab.databaseName = dbName
                }
                if let searchPath = report.currentSearchPath {
                    tab.searchPath = searchPath
                }
                tab.disconnectedTransactionLost = report.disconnectedUnknown
                tab.statusMessage = report.errorMessage
            }
            refreshVerificationsAndMenuBar()
            refreshQueryHistory()
            if report.errorMessage == nil, !report.disconnectedUnknown, report.transactionState == .autoCommit {
                let targetDb = report.currentDatabase ?? state.databaseName
                await refreshOpenTableSchemasAfterSqlDdl(databaseName: targetDb, executedSql: state.sqlText)
            }
        } catch {
            tabRegistry.updateSqlTab(id: tabId) { tab in
                tab.isRunning = false
                tab.statusMessage = error.localizedDescription
            }
            refreshVerificationsAndMenuBar()
        }
    }

    func commitSqlTabTransaction(tabId: String) async {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .sql(state) = item,
              let sessionId = state.sessionId
        else { return }
        do {
            let txState = try await engine.commitTx(sessionId: sessionId)
            tabRegistry.updateSqlTab(id: tabId) { $0.transactionState = txState }
        } catch {
            tabRegistry.updateSqlTab(id: tabId) { $0.statusMessage = error.localizedDescription }
        }
    }

    func rollbackSqlTabTransaction(tabId: String) async {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .sql(state) = item,
              let sessionId = state.sessionId
        else { return }
        do {
            let txState = try await engine.rollbackTx(sessionId: sessionId)
            tabRegistry.updateSqlTab(id: tabId) {
                $0.transactionState = txState
                $0.statusMessage = "已回滚当前查询会话事务。"
            }
        } catch {
            tabRegistry.updateSqlTab(id: tabId) { $0.statusMessage = error.localizedDescription }
        }
    }

    /// Saves local `.sql` file or updates linked saved query (`⌘S` strictly writes locally, NEVER submits DB writes).
    func saveSqlTabToLocalFile(tabId: String) {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .sql(state) = item
        else { return }

        // If bound to a persisted saved query (without a local file), `⌘S` updates the local saved query in SQLite.
        let linkedFavorite: AppSavedQueryEntry? = state.fileURL == nil
            ? state.linkedSavedQueryId.flatMap { id in
                savedQueries.first { $0.savedQueryId == id }
            }
            : nil
        if let existing = linkedFavorite {
            let draft = AppSavedQueryDraft(
                savedQueryId: existing.savedQueryId,
                connectionId: existing.connectionId,
                engineKind: existing.engineKind,
                title: existing.title,
                databaseName: existing.databaseName,
                schemaName: existing.schemaName,
                sqlText: state.sqlText,
                folderName: existing.folderName,
                isPinned: existing.isPinned
            )
            if let updated = upsertSavedQuery(draft, linkToTabId: tabId) {
                tabRegistry.updateSqlTab(id: tabId) { tab in
                    tab.savedDiskText = tab.sqlText
                    tab.statusMessage = "已更新本地收藏：\(updated.title)"
                }
            }
            return
        }

        let targetURL: URL?
        if let existing = state.fileURL {
            targetURL = existing
        } else {
            let panel = NSSavePanel()
            panel.nameFieldStringValue = "\(state.title).sql"
            targetURL = panel.runModal() == .OK ? panel.url : nil
        }

        guard let url = targetURL else { return }
        do {
            try state.sqlText.write(to: url, atomically: true, encoding: .utf8)
            tabRegistry.updateSqlTab(id: tabId) { tab in
                tab.fileURL = url
                tab.title = url.lastPathComponent
                tab.savedDiskText = tab.sqlText
                tab.statusMessage = "已保存本地文件：\(url.lastPathComponent)"
            }
            recordRecentFile(url: url.standardizedFileURL)
        } catch {
            statusMessage = "保存本地 SQL 文件失败：\(error.localizedDescription)"
        }
    }

    func requestCloseTab(id: String) async {
        guard let item = tabRegistry.tabs.first(where: { $0.id == id }) else { return }
        switch item {
        case let .table(state):
            let decision = CloseProtectionGuard.evaluateTableTabClose(
                tabTitle: state.tabTitle,
                editDraft: state.editDraft,
                schemaDraft: state.schemaDraft
            )
            if decision == .allowImmediateClose {
                tabRegistry.removeTab(id: id)
            } else {
                pendingCloseDecision = (tabId: id, decision: decision)
            }
        case let .sql(state):
            let decision = CloseProtectionGuard.evaluateSqlTabClose(
                tabTitle: state.title,
                transactionState: state.transactionState,
                isDirtyLocalFile: state.isDirty
            )
            if decision == .allowImmediateClose {
                await closeSqlTabImmediately(id: id, rollbackFirst: false)
            } else {
                pendingCloseDecision = (tabId: id, decision: decision)
            }
        }
    }

    func closeSqlTabImmediately(id: String, rollbackFirst: Bool) async {
        defer {
            tabRegistry.removeTab(id: id)
            pendingCloseDecision = nil
        }
        guard let item = tabRegistry.tabs.first(where: { $0.id == id }),
              case let .sql(state) = item,
              let sessionId = state.sessionId
        else { return }
        if rollbackFirst {
            _ = try? await engine.rollbackTx(sessionId: sessionId)
        }
        _ = try? await engine.closeSession(sessionId: sessionId)
    }

    func clearVerificationManually(verificationId: String, reason: String) {
        do {
            _ = try engine.clearVerificationManually(verificationId: verificationId, reason: reason)
            refreshVerificationsAndMenuBar()
        } catch {
            statusMessage = error.localizedDescription
        }
    }

    func refreshVerificationsAndMenuBar() {
        openVerifications = (try? engine.listOpenVerifications()) ?? []
        if let summary = try? engine.attentionSummary() {
            attentionSummary = summary
        }
        let anyRunning = sqlTabs.contains { $0.isRunning } || attentionSummary.runningTaskCount > 0
        StatusBarController.shared.updateActivity(
            hasRunningWork: anyRunning,
            hasPendingVerification: !openVerifications.isEmpty || attentionSummary.failedAttentionCount > 0
        )
    }

    func refreshQueryHistory() {
        refreshQueryHistoryPage(resetPagination: true)
    }

    func closeAllSessions() async {
        markClosing()
        let metaId = metadataSessionId
        metadataSessionId = nil
        if let metaId {
            _ = try? await engine.closeSession(sessionId: metaId)
        }

        let browseId = browseSessionId
        browseSessionId = nil
        if let browseId {
            _ = try? await engine.closeSession(sessionId: browseId)
        }

        var sqlSessionIds: [UInt64] = []
        for sql in sqlTabs {
            let tabId = "sql:\(sql.id.uuidString)"
            if let sid = sql.sessionId {
                sqlSessionIds.append(sid)
            }
            tabRegistry.updateSqlTab(id: tabId) { tab in
                tab.sessionId = nil
                tab.isRunning = false
            }
        }
        for sid in sqlSessionIds {
            _ = try? await engine.closeSession(sessionId: sid)
        }
    }

    private func resolveExecScope(text: String, selectionUTF16: NSRange) -> AppExecScope {
        let utf16View = text.utf16
        let startIdx = utf16View.index(
            utf16View.startIndex,
            offsetBy: min(selectionUTF16.location, utf16View.count)
        )
        let startByte = UInt64(text.utf8.distance(from: text.startIndex, to: startIdx))
        if selectionUTF16.length > 0 {
            let endIdx = utf16View.index(
                utf16View.startIndex,
                offsetBy: min(selectionUTF16.location + selectionUTF16.length, utf16View.count)
            )
            let endByte = UInt64(text.utf8.distance(from: text.startIndex, to: endIdx))
            return .selection(startByte: startByte, endByte: endByte)
        }
        return .currentStatement(cursorByte: startByte)
    }

    /// Background read-only refresh triggered after a hand-written SQL tab finishes executing DDL.
    func refreshOpenTableSchemasAfterSqlDdl(databaseName: String, executedSql: String) async {
        guard SqlDdlChangeDetector.containsSchemaMutation(executedSql) else { return }
        if SqlDdlChangeDetector.containsTableCatalogMutation(executedSql) {
            await loadLazyRootTree()
        }
        guard let metaId = metadataSessionId ?? browseSessionId else { return }
        let matchingTabs = tabRegistry.tabs.compactMap { item -> OpenTableRefreshCandidate? in
            guard case let .table(tab) = item,
                  databaseName.isEmpty || tab.target.database == databaseName
            else { return nil }
            return OpenTableRefreshCandidate(
                tabId: "table:\(tab.id)",
                target: tab.target,
                oldDigest: tab.schemaSnapshot?.schemaDigest,
                hasDraft: tab.schemaDraft.hasChanges
            )
        }
        for entry in matchingTabs {
            guard let snap = try? await engine.captureTableSchema(sessionId: metaId, target: entry.target) else {
                continue
            }
            if entry.oldDigest != nil, snap.schemaDigest == entry.oldDigest {
                continue
            }
            if entry.hasDraft {
                tabRegistry.updateTableTab(id: entry.tabId) {
                    $0.externalSchemaNotice = "检测到表「\(entry.target.objectName)」结构已在 SQL 标签更新，建议放弃本地草稿并刷新最新结构。"
                }
            } else {
                tabRegistry.updateTableTab(id: entry.tabId) {
                    $0.schemaSnapshot = snap
                    $0.externalSchemaNotice = nil
                }
            }
        }
    }
}

private struct OpenTableRefreshCandidate {
    let tabId: String
    let target: AppObjectIdentity
    let oldDigest: String?
    let hasDraft: Bool
}
