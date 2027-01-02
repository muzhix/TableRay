import SwiftUI

/// Bottom-bar favorite button for SQL tabs: saves or updates a persisted local saved query.
struct SqlFavoriteButton: View {
    @Bindable var controller: ConnectedWorkspaceController
    let tabId: String
    let state: SqlTabDocumentState

    @State private var favoriteSheetPayload: SavedQuerySheetPayload?

    var body: some View {
        Group {
            if state.linkedSavedQueryId != nil {
                Menu {
                    Button("更新关联收藏 (⌘S)") {
                        controller.saveSqlTabToLocalFile(tabId: tabId)
                    }
                    Button("编辑收藏属性…") {
                        openFavoriteSheet(asNewCopy: false)
                    }
                    Button("另存为新收藏…") {
                        openFavoriteSheet(asNewCopy: true)
                    }
                } label: {
                    Image(systemName: "star.fill")
                        .font(.system(size: 11.5))
                        .foregroundStyle(SemanticTokens.warningAccent)
                        .frame(width: 22, height: 22)
                        .contentShape(Rectangle())
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .help("已关联本地收藏查询")
            } else {
                Button {
                    openFavoriteSheet(asNewCopy: true)
                } label: {
                    Image(systemName: "star")
                        .font(.system(size: 11.5))
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .frame(width: 22, height: 22)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("收藏此 SQL 查询到左侧「查询」列表")
            }
        }
        .sheet(item: $favoriteSheetPayload) { payload in
            SavedQueryEditorSheet(
                existingId: payload.existingId,
                connectionId: controller.profile.connectionId,
                dialect: controller.profile.engineKind,
                availableDatabases: controller.discoveredDatabases.filter { !$0.isSystem }.map(\.name),
                initialTitle: payload.title,
                initialSql: payload.sqlText,
                initialDatabase: payload.databaseName,
                initialSchema: payload.schemaName,
                initialIsGlobal: payload.isGlobal,
                initialIsPinned: payload.isPinned,
                onSave: { draft in
                    _ = controller.upsertSavedQuery(draft, linkToTabId: payload.linkToTabId)
                    favoriteSheetPayload = nil
                },
                onCancel: { favoriteSheetPayload = nil }
            )
        }
    }

    private func openFavoriteSheet(asNewCopy: Bool) {
        let existing = asNewCopy
            ? nil
            : state.linkedSavedQueryId.flatMap { id in
                controller.savedQueries.first { $0.savedQueryId == id }
            }
        if let existing {
            favoriteSheetPayload = SavedQuerySheetPayload(
                existingId: existing.savedQueryId,
                title: existing.title,
                sqlText: state.sqlText,
                databaseName: existing.databaseName,
                schemaName: existing.schemaName,
                isGlobal: existing.isGlobalDialectScope,
                isPinned: existing.isPinned,
                linkToTabId: tabId
            )
        } else {
            let suggested = ConnectedWorkspaceController.suggestedFavoriteTitle(
                for: state.sqlText,
                fallback: state.title
            )
            favoriteSheetPayload = SavedQuerySheetPayload(
                existingId: nil,
                title: suggested,
                sqlText: state.sqlText,
                databaseName: state.databaseName.isEmpty ? controller.activeDatabaseName : state.databaseName,
                schemaName: state.searchPath,
                isGlobal: false,
                isPinned: false,
                linkToTabId: tabId
            )
        }
    }
}
