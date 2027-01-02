import AppKit
import SwiftUI

/// Rich sidebar History panel with SafetyProfile notice, debounced search, filters, date grouping,
/// and single-click inline expansion (`docs/sidebar-queries-history-design.md §5`).
public struct WorkspaceSidebarHistoryView: View {
    @Bindable public var controller: ConnectedWorkspaceController

    @State private var expandedHistoryId: String?
    @State private var searchDebounceTask: Task<Void, Never>?
    @State private var favoritingEntry: AppQueryHistoryEntry?

    public init(controller: ConnectedWorkspaceController) {
        self.controller = controller
    }

    private var hasActiveFilter: Bool {
        !controller.queryHistorySearchText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || controller.queryHistoryCurrentDbOnly
            || controller.queryHistoryStatusFilter != .all
    }

    public var body: some View {
        VStack(spacing: 0) {
            safetyBanner
            searchAndFilterHeader
            Divider()
            contentBody
        }
        .onAppear { controller.refreshQueryHistoryPage(resetPagination: true) }
        .onChange(of: controller.queryHistorySearchText) { _, _ in
            searchDebounceTask?.cancel()
            searchDebounceTask = Task {
                try? await Task.sleep(for: .milliseconds(200))
                guard !Task.isCancelled else { return }
                controller.refreshQueryHistoryPage(resetPagination: true)
            }
        }
        .onChange(of: controller.queryHistoryCurrentDbOnly) { _, _ in
            controller.refreshQueryHistoryPage(resetPagination: true)
        }
        .onChange(of: controller.queryHistoryStatusFilter) { _, _ in
            controller.refreshQueryHistoryPage(resetPagination: true)
        }
        .sheet(item: $favoritingEntry) { entry in
            SavedQueryEditorSheet(
                existingId: nil,
                connectionId: controller.profile.connectionId,
                dialect: controller.profile.engineKind,
                availableDatabases: controller.discoveredDatabases.filter { !$0.isSystem }.map(\.name),
                initialTitle: ConnectedWorkspaceController.suggestedFavoriteTitle(
                    for: entry.sqlText,
                    fallback: "历史查询收藏"
                ),
                initialSql: entry.sqlText,
                initialDatabase: entry.databaseName.isEmpty ? controller.activeDatabaseName : entry.databaseName,
                initialSchema: entry.schemaName,
                initialIsGlobal: false,
                initialIsPinned: false,
                onSave: { draft in
                    _ = controller.upsertSavedQuery(draft)
                    favoritingEntry = nil
                },
                onCancel: { favoritingEntry = nil }
            )
        }
    }

    @ViewBuilder
    private var safetyBanner: some View {
        if controller.profile.safetyProfile != .standard {
            HStack(spacing: 6) {
                Image(systemName: "shield.fill")
                    .font(.caption2)
                    .foregroundStyle(SemanticTokens.warningAccent)
                Text("当前处于「\(controller.profile.safetyProfile.rawValue)」档位，查询历史默认不写入本地磁盘。")
                    .font(.caption2)
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(SemanticTokens.controlBackground)
            Divider()
        }
    }

    private var searchAndFilterHeader: some View {
        HStack(spacing: 6) {
            HStack(spacing: 5) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 11))
                    .foregroundStyle(SemanticTokens.tertiaryText)
                TextField("搜索历史 SQL…", text: $controller.queryHistorySearchText)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12))
                if !controller.queryHistorySearchText.isEmpty {
                    Button {
                        controller.queryHistorySearchText = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 11))
                            .foregroundStyle(SemanticTokens.tertiaryText)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 7)
            .padding(.vertical, 4)
            .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 6))
            .overlay(
                RoundedRectangle(cornerRadius: 6)
                    .strokeBorder(SemanticTokens.separator.opacity(0.65), lineWidth: 0.5)
            )

            Menu {
                Toggle("仅当前库", isOn: $controller.queryHistoryCurrentDbOnly)
                Divider()
                Picker("执行状态", selection: $controller.queryHistoryStatusFilter) {
                    ForEach(AppQueryHistoryStatusFilter.allCases) { filter in
                        Text(filter.rawValue).tag(filter)
                    }
                }
            } label: {
                Image(systemName: "line.3.horizontal.decrease")
                    .font(.system(size: 11.5))
                    .foregroundStyle(
                        (controller.queryHistoryCurrentDbOnly || controller.queryHistoryStatusFilter != .all)
                            ? SemanticTokens.environmentDev
                            : SemanticTokens.secondaryText
                    )
                    .frame(width: 22, height: 22)
                    .contentShape(Rectangle())
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .help("按库与执行状态筛选历史")
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
    }

    @ViewBuilder
    private var contentBody: some View {
        if controller.queryHistory.isEmpty {
            VStack(spacing: 8) {
                Image(systemName: controller.profile.safetyProfile == .standard ? "clock" : "shield.lefthalf.filled")
                    .font(.title3)
                    .foregroundStyle(SemanticTokens.tertiaryText)
                if hasActiveFilter {
                    Text("未找到匹配的历史记录")
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.secondaryText)
                    Button("清除筛选") {
                        controller.queryHistorySearchText = ""
                        controller.queryHistoryCurrentDbOnly = false
                        controller.queryHistoryStatusFilter = .all
                    }
                    .controlSize(.small)
                } else if controller.profile.safetyProfile != .standard {
                    Text("安全护栏档位下不自动记录磁盘历史")
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .multilineTextAlignment(.center)
                } else {
                    Text("暂无本地查询历史")
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .padding(16)
        } else {
            let sections = QueryHistoryDateGrouper.group(controller.queryHistory)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    ForEach(sections) { section in
                        VStack(alignment: .leading, spacing: 6) {
                            Text(verbatim: section.bucket.rawValue)
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(SemanticTokens.secondaryText)
                                .padding(.horizontal, 4)

                            ForEach(section.entries) { entry in
                                HistoryCardRowView(
                                    entry: entry,
                                    isExpanded: expandedHistoryId == entry.historyId,
                                    canInsertIntoActiveSql: isActiveTabSql,
                                    onToggleExpand: {
                                        expandedHistoryId = expandedHistoryId == entry.historyId
                                            ? nil
                                            : entry.historyId
                                    },
                                    onOpenInNewTab: { openHistoryInNewTab(entry) },
                                    onInsertIntoCurrent: { _ = controller.insertSqlIntoActiveSqlTab(entry.sqlText) },
                                    onCopySql: { copyToPasteboard(entry.sqlText) },
                                    onFavorite: { favoritingEntry = entry },
                                    onDelete: {
                                        if expandedHistoryId == entry.historyId {
                                            expandedHistoryId = nil
                                        }
                                        controller.deleteQueryHistoryEntry(entry)
                                    }
                                )
                            }
                        }
                    }

                    if controller.queryHistoryHasMore {
                        Button("加载更多历史…") {
                            controller.refreshQueryHistoryPage(resetPagination: false)
                        }
                        .controlSize(.small)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 4)
                    }
                }
                .padding(8)
            }
        }
    }

    private var isActiveTabSql: Bool {
        guard let active = controller.activeTab else { return false }
        if case .sql = active { return true }
        return false
    }

    private func openHistoryInNewTab(_ entry: AppQueryHistoryEntry) {
        Task {
            await controller.openNewSqlTab(
                database: entry.databaseName.isEmpty ? nil : entry.databaseName,
                schema: entry.schemaName,
                initialSql: entry.sqlText
            )
        }
    }

    private func copyToPasteboard(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }
}
