import AppKit
import SwiftUI

/// Native recessed-rail + elevated-card document tab bar (`docs/workspace-ui-redesign.md §4.4`).
public struct WorkspaceTabBar: View {
    public let tabs: [WorkspaceTabItem]
    public let activeTabId: String?
    public let titleForTab: (WorkspaceTabItem) -> String
    public let onSelectTab: (String) -> Void
    public let onCloseTab: (String) -> Void
    public let onCloseOtherTabs: (String) -> Void
    public let onNewSqlTab: () -> Void

    public init(
        tabs: [WorkspaceTabItem],
        activeTabId: String?,
        titleForTab: @escaping (WorkspaceTabItem) -> String,
        onSelectTab: @escaping (String) -> Void,
        onCloseTab: @escaping (String) -> Void,
        onCloseOtherTabs: @escaping (String) -> Void,
        onNewSqlTab: @escaping () -> Void
    ) {
        self.tabs = tabs
        self.activeTabId = activeTabId
        self.titleForTab = titleForTab
        self.onSelectTab = onSelectTab
        self.onCloseTab = onCloseTab
        self.onCloseOtherTabs = onCloseOtherTabs
        self.onNewSqlTab = onNewSqlTab
    }

    public var body: some View {
        HStack(spacing: 0) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 2) {
                    ForEach(Array(tabs.enumerated()), id: \.element.id) { index, tab in
                        let isActive = tab.id == activeTabId
                        let nextIsActive = index + 1 < tabs.count && tabs[index + 1].id == activeTabId
                        WorkspaceTabCard(
                            tab: tab,
                            displayTitle: titleForTab(tab),
                            isActive: isActive,
                            onSelect: { onSelectTab(tab.id) },
                            onClose: { onCloseTab(tab.id) },
                            onCloseOthers: { onCloseOtherTabs(tab.id) }
                        )
                        if index + 1 < tabs.count, !isActive, !nextIsActive {
                            Rectangle()
                                .fill(SemanticTokens.separator.opacity(0.6))
                                .frame(width: 1, height: 14)
                        }
                    }
                }
                .padding(.horizontal, 6)
                .padding(.vertical, 3)
            }

            Divider()
                .frame(height: 16)
                .padding(.horizontal, 2)

            HStack(spacing: 2) {
                Button(action: onNewSqlTab) {
                    Image(systemName: "plus")
                        .font(.system(size: 11.5, weight: .medium))
                        .frame(width: 24, height: 24)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .foregroundStyle(SemanticTokens.secondaryText)
                .help("新建独立 SQL 标签 (⌘T)")

                if tabs.count > 1 {
                    Menu {
                        ForEach(tabs) { tab in
                            Button {
                                onSelectTab(tab.id)
                            } label: {
                                Label(
                                    titleForTab(tab),
                                    systemImage: tab.isTableTab ? "tablecells" : "terminal"
                                )
                            }
                        }
                    } label: {
                        Image(systemName: "chevron.down")
                            .font(.system(size: 10, weight: .medium))
                            .frame(width: 22, height: 24)
                            .contentShape(Rectangle())
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .help("快速切换已打开标签")
                }
            }
            .padding(.trailing, 6)
        }
        .frame(height: 32)
        .background(SemanticTokens.underPageBackground)
    }
}

private struct WorkspaceTabCard: View {
    let tab: WorkspaceTabItem
    let displayTitle: String
    let isActive: Bool
    let onSelect: () -> Void
    let onClose: () -> Void
    let onCloseOthers: () -> Void

    @State private var isHovering = false

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: tab.isTableTab ? "tablecells" : "terminal")
                .font(.system(size: 11))
                .foregroundStyle(iconColor)

            Text(verbatim: displayTitle)
                .font(SemanticTokens.tabTitleFont(isActive: isActive))
                .foregroundStyle(isActive ? SemanticTokens.primaryText : SemanticTokens.secondaryText)
                .lineLimit(1)
                .truncationMode(.tail)

            Spacer(minLength: 4)

            trailingAccessory
        }
        .padding(.horizontal, 9)
        .frame(minWidth: 112, maxWidth: 210, minHeight: 25, maxHeight: 25)
        .background(cardBackground)
        .overlay(
            RoundedRectangle(cornerRadius: 6)
                .strokeBorder(
                    isActive ? SemanticTokens.separator.opacity(0.7) : Color.clear,
                    lineWidth: 0.5
                )
        )
        .contentShape(Rectangle())
        .onTapGesture(perform: onSelect)
        .onHover { hovering in
            isHovering = hovering
        }
        .help(tooltipText)
        .contextMenu {
            Button("关闭标签", action: onClose)
            Button("关闭其他标签", action: onCloseOthers)
            if case let .table(state) = tab {
                Divider()
                Button("复制完整对象名") {
                    copyQualifiedName(state.target)
                }
            }
        }
    }

    @ViewBuilder
    private var cardBackground: some View {
        if isActive {
            RoundedRectangle(cornerRadius: 6)
                .fill(SemanticTokens.windowBackground)
                .shadow(color: Color.black.opacity(0.06), radius: 1, y: 0.5)
        } else if isHovering {
            RoundedRectangle(cornerRadius: 6)
                .fill(SemanticTokens.controlBackground.opacity(0.65))
        } else {
            Color.clear
        }
    }

    private var iconColor: Color {
        if !isActive {
            return SemanticTokens.tertiaryText
        }
        return tab.isTableTab ? SemanticTokens.environmentDev : SemanticTokens.environmentTest
    }

    @ViewBuilder
    private var trailingAccessory: some View {
        let statusDotColor = tabStatusDotColor
        if isHovering || (isActive && statusDotColor == nil) {
            Button(action: onClose) {
                Image(systemName: "xmark")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .frame(width: 14, height: 14)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("关闭标签 (⌘W)")
        } else if let dotColor = statusDotColor {
            Circle()
                .fill(dotColor)
                .frame(width: 6, height: 6)
                .frame(width: 14, height: 14)
        } else {
            Color.clear.frame(width: 14, height: 14)
        }
    }

    private var tabStatusDotColor: Color? {
        guard case let .sql(state) = tab else { return nil }
        if state.transactionState == .inTransactionAborted {
            return SemanticTokens.dangerAccent
        }
        if state.transactionState == .inTransaction {
            return SemanticTokens.warningAccent
        }
        if state.isDirty {
            return SemanticTokens.environmentDev
        }
        return nil
    }

    private var tooltipText: String {
        switch tab {
        case let .table(state):
            if let schema = state.target.schema, !schema.isEmpty {
                return "\(state.target.database).\(schema).\(state.target.objectName)"
            }
            return "\(state.target.database).\(state.target.objectName)"
        case let .sql(state):
            if let fileURL = state.fileURL {
                return fileURL.path
            }
            return state.databaseName.isEmpty ? state.title : "\(state.title) · \(state.databaseName)"
        }
    }

    private func copyQualifiedName(_ target: AppObjectIdentity) {
        let qualified = if let schema = target.schema, !schema.isEmpty {
            "\(target.database).\(schema).\(target.objectName)"
        } else {
            "\(target.database).\(target.objectName)"
        }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(qualified, forType: .string)
    }
}

private extension WorkspaceTabItem {
    var isTableTab: Bool {
        if case .table = self { return true }
        return false
    }
}
