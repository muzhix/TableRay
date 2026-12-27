import AppKit
import SwiftUI

struct SavedQuerySheetPayload: Identifiable {
    let id = UUID()
    let existingId: String?
    let title: String
    let sqlText: String
    let databaseName: String?
    let schemaName: String?
    let isGlobal: Bool
    let isPinned: Bool
    let linkToTabId: String?

    init(
        existingId: String?,
        title: String,
        sqlText: String,
        databaseName: String?,
        schemaName: String?,
        isGlobal: Bool,
        isPinned: Bool,
        linkToTabId: String?
    ) {
        self.existingId = existingId
        self.title = title
        self.sqlText = sqlText
        self.databaseName = databaseName
        self.schemaName = schemaName
        self.isGlobal = isGlobal
        self.isPinned = isPinned
        self.linkToTabId = linkToTabId
    }

    init(from entry: AppSavedQueryEntry) {
        existingId = entry.savedQueryId
        title = entry.title
        sqlText = entry.sqlText
        databaseName = entry.databaseName
        schemaName = entry.schemaName
        isGlobal = entry.isGlobalDialectScope
        isPinned = entry.isPinned
        linkToTabId = nil
    }
}

struct SidebarSectionHeader: View {
    let title: String
    let count: Int
    @Binding var isExpanded: Bool
    var trailingAction: (() -> Void)?
    var trailingHelp: String = ""

    var body: some View {
        HStack(spacing: 4) {
            Button {
                isExpanded.toggle()
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: isExpanded ? "chevron.down" : "chevron.right")
                        .font(.system(size: 9, weight: .semibold))
                        .frame(width: 10)
                    Text(verbatim: "\(title) (\(count))")
                        .font(.system(size: 11, weight: .semibold))
                }
                .foregroundStyle(SemanticTokens.secondaryText)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, 2)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if let trailingAction {
                Button(action: trailingAction) {
                    Image(systemName: "plus")
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .frame(width: 18, height: 18)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(trailingHelp)
            }
        }
        .padding(.horizontal, 4)
    }
}

struct SavedQueryRowView: View {
    let entry: AppSavedQueryEntry
    let isActive: Bool
    let onSelect: () -> Void
    let onOpenCopy: () -> Void
    let onEdit: () -> Void
    let onTogglePin: () -> Void
    let onCopySql: () -> Void
    let onDelete: () -> Void

    @State private var isHovering = false

    private var subtitle: String {
        let scopeLabel = entry.isGlobalDialectScope ? "通用" : (entry.databaseName ?? "默认库")
        let sqlPreview = entry.sqlText
            .replacingOccurrences(of: "\n", with: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return sqlPreview.isEmpty ? scopeLabel : "\(scopeLabel) · \(sqlPreview)"
    }

    var body: some View {
        Button(action: onSelect) {
            HStack(spacing: 6) {
                Image(systemName: "star.fill")
                    .font(.system(size: 10.5))
                    .foregroundStyle(SemanticTokens.warningAccent)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: entry.title)
                        .font(.system(size: 12, weight: isActive ? .semibold : .regular))
                        .foregroundStyle(SemanticTokens.primaryText)
                        .lineLimit(1)
                    Text(verbatim: subtitle)
                        .font(.system(size: 10.5, design: .monospaced))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                        .lineLimit(1)
                }
                Spacer(minLength: 4)
                if entry.isPinned {
                    Image(systemName: "pin.fill")
                        .font(.system(size: 9.5))
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(rowBackground, in: RoundedRectangle(cornerRadius: 6))
            .overlay(
                RoundedRectangle(cornerRadius: 6)
                    .strokeBorder(
                        isActive ? SemanticTokens.separator.opacity(0.55) : Color.clear,
                        lineWidth: 0.5
                    )
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { isHovering = $0 }
        .contextMenu {
            Button("打开 / 聚焦标签", action: onSelect)
            Button("在新标签中打开副本", action: onOpenCopy)
            Divider()
            Button("重命名 / 编辑属性…", action: onEdit)
            Button(entry.isPinned ? "取消置顶" : "置顶", action: onTogglePin)
            Button("复制 SQL", action: onCopySql)
            Divider()
            Button("删除收藏…", role: .destructive, action: onDelete)
        }
        .help("点击打开或聚焦收藏标签（绝不自动执行）")
    }

    private var rowBackground: Color {
        if isActive { return SemanticTokens.textBackground }
        return isHovering ? SemanticTokens.subtleSurface : Color.clear
    }
}

struct OpenSqlTabRowView: View {
    let sqlTab: SqlTabDocumentState
    let isSelected: Bool
    let onSelect: () -> Void
    let onClose: () -> Void
    let onCloseOthers: () -> Void
    let onSaveLocal: () -> Void
    let onFavorite: () -> Void

    @State private var isHovering = false

    private var iconName: String {
        if sqlTab.linkedSavedQueryId != nil { return "star.square" }
        if sqlTab.fileURL != nil { return "doc.text" }
        return "terminal"
    }

    var body: some View {
        HStack(spacing: 6) {
            Button(action: onSelect) {
                HStack(spacing: 6) {
                    Image(systemName: iconName)
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.environmentTest)
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 4) {
                            Text(verbatim: sqlTab.title)
                                .font(.system(size: 12, weight: isSelected ? .semibold : .regular))
                                .foregroundStyle(SemanticTokens.primaryText)
                                .lineLimit(1)
                            if sqlTab.isDirty {
                                Circle()
                                    .fill(SemanticTokens.environmentDev)
                                    .frame(width: 5, height: 5)
                            }
                        }
                        Text(verbatim: sqlTab.databaseName.isEmpty ? "默认会话" : sqlTab.databaseName)
                            .font(.system(size: 10.5, design: .monospaced))
                            .foregroundStyle(SemanticTokens.tertiaryText)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 4)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            trailingAccessory
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(rowBackground, in: RoundedRectangle(cornerRadius: 6))
        .overlay(
            RoundedRectangle(cornerRadius: 6)
                .strokeBorder(
                    isSelected ? SemanticTokens.separator.opacity(0.55) : Color.clear,
                    lineWidth: 0.5
                )
        )
        .contentShape(Rectangle())
        .onHover { isHovering = $0 }
        .contextMenu {
            Button("切换至此标签", action: onSelect)
            Button(sqlTab.linkedSavedQueryId == nil ? "收藏此查询…" : "编辑关联收藏…", action: onFavorite)
            Button("保存本地 SQL… (⌘S)", action: onSaveLocal)
            Divider()
            Button("关闭标签", action: onClose)
            Button("关闭其他标签", action: onCloseOthers)
        }
    }

    @ViewBuilder
    private var trailingAccessory: some View {
        if isHovering {
            Button(action: onClose) {
                Image(systemName: "xmark")
                    .font(.system(size: 9.5, weight: .semibold))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .frame(width: 16, height: 16)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("关闭标签 (⌘W)")
        } else if sqlTab.transactionState.isActiveOrAborted {
            Circle()
                .fill(
                    sqlTab.transactionState == .inTransactionAborted
                        ? SemanticTokens.dangerAccent
                        : SemanticTokens.warningAccent
                )
                .frame(width: 6, height: 6)
        }
    }

    private var rowBackground: Color {
        if isSelected { return SemanticTokens.textBackground }
        return isHovering ? SemanticTokens.subtleSurface : Color.clear
    }
}

struct RecentSqlFileRowView: View {
    let entry: AppRecentSqlFileEntry
    let onOpen: () -> Void
    let onRevealInFinder: () -> Void
    let onImportAsFavorite: () -> Void
    let onRemove: () -> Void
    let onClearAll: () -> Void

    @State private var isHovering = false

    private var abbreviatedDir: String {
        let dir = (entry.filePath as NSString).deletingLastPathComponent
        return (dir as NSString).abbreviatingWithTildeInPath
    }

    var body: some View {
        Button(action: onOpen) {
            HStack(spacing: 6) {
                Image(systemName: "doc.text")
                    .font(.system(size: 11))
                    .foregroundStyle(SemanticTokens.secondaryText)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: entry.displayName)
                        .font(.system(size: 12))
                        .foregroundStyle(SemanticTokens.primaryText)
                        .lineLimit(1)
                    Text(verbatim: abbreviatedDir)
                        .font(.system(size: 10.5, design: .monospaced))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                Spacer(minLength: 4)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(isHovering ? SemanticTokens.subtleSurface : Color.clear, in: RoundedRectangle(cornerRadius: 6))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { isHovering = $0 }
        .contextMenu {
            Button("打开本地文件", action: onOpen)
            Button("在访达中显示", action: onRevealInFinder)
            Button("导入为收藏查询…", action: onImportAsFavorite)
            Divider()
            Button("从最近列表移除", action: onRemove)
            Button("清空最近文件记录", role: .destructive, action: onClearAll)
        }
        .help(entry.filePath)
    }
}
