import AppKit
import SwiftUI

enum ChangePreviewDrawerTab: String, CaseIterable, Identifiable {
    case sql = "SQL 预览"
    case diff = "变更明细"

    var id: String { rawValue }
}

/// Non-modal collapsible bottom drawer showing syntax-highlighted SQL preview and structured diff
/// with two-way grid navigation and per-item revert (`docs/row-commit-transaction-ux-design.md §3.3`).
public struct TableChangePreviewDrawer: View {
    public let state: TableTabDocumentState
    public let profile: AppConnectionProfile
    @Binding public var drawerHeight: CGFloat
    public let maxDrawerHeight: CGFloat
    public let onClose: () -> Void
    public let onCopySql: (String) -> Void
    public let onOpenInSqlTab: (String) -> Void
    public let onLocateGridRow: (Int, Int?) -> Void
    public let onRevertUpdatedCell: (Int, Int) -> Void
    public let onToggleDeleteRow: (Int) -> Void
    public let onRemoveInsertedRow: (Int) -> Void

    @State private var activeTab: ChangePreviewDrawerTab = .sql
    @State private var sqlRenderMode: SqlPreviewRenderMode = .readableValues
    @State private var dragStartHeight: CGFloat?
    @Environment(\.colorScheme) private var colorScheme

    public init(
        state: TableTabDocumentState,
        profile: AppConnectionProfile,
        drawerHeight: Binding<CGFloat>,
        maxDrawerHeight: CGFloat = 380,
        onClose: @escaping () -> Void,
        onCopySql: @escaping (String) -> Void,
        onOpenInSqlTab: @escaping (String) -> Void,
        onLocateGridRow: @escaping (Int, Int?) -> Void,
        onRevertUpdatedCell: @escaping (Int, Int) -> Void,
        onToggleDeleteRow: @escaping (Int) -> Void,
        onRemoveInsertedRow: @escaping (Int) -> Void
    ) {
        self.state = state
        self.profile = profile
        _drawerHeight = drawerHeight
        self.maxDrawerHeight = maxDrawerHeight
        self.onClose = onClose
        self.onCopySql = onCopySql
        self.onOpenInSqlTab = onOpenInSqlTab
        self.onLocateGridRow = onLocateGridRow
        self.onRevertUpdatedCell = onRevertUpdatedCell
        self.onToggleDeleteRow = onToggleDeleteRow
        self.onRemoveInsertedRow = onRemoveInsertedRow
    }

    private var effectiveHeight: CGFloat {
        min(drawerHeight, max(100, maxDrawerHeight))
    }

    public var body: some View {
        VStack(spacing: 0) {
            resizeHandle
            headerBar
            Divider()
            contentBody
        }
        .frame(height: effectiveHeight)
        .background(SemanticTokens.textBackground)
    }

    private var resizeHandle: some View {
        ZStack {
            Rectangle()
                .fill(SemanticTokens.separator)
                .frame(height: 1)
            Capsule()
                .fill(SemanticTokens.tertiaryText.opacity(0.45))
                .frame(width: 34, height: 3)
        }
        .frame(maxWidth: .infinity)
        .frame(height: 7)
        .contentShape(Rectangle())
        .onHover { hovering in
            if hovering {
                NSCursor.resizeUpDown.push()
            } else {
                NSCursor.pop()
            }
        }
        .gesture(
            DragGesture(minimumDistance: 1)
                .onChanged { value in
                    let base = dragStartHeight ?? effectiveHeight
                    if dragStartHeight == nil {
                        dragStartHeight = base
                    }
                    let proposed = base - value.translation.height
                    drawerHeight = min(max(100, maxDrawerHeight), max(100, proposed))
                }
                .onEnded { _ in
                    dragStartHeight = nil
                }
        )
    }

    private var headerBar: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            tabPicker
            Divider().frame(height: 14)
            targetIdentitySummary
            Spacer(minLength: 6)
            if activeTab == .sql {
                sqlHeaderControls
            }
            Button(action: onClose) {
                Image(systemName: "xmark")
                    .font(.system(size: 10.5, weight: .semibold))
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .foregroundStyle(SemanticTokens.secondaryText)
            .help("收起预览抽屉 (Esc)")
        }
        .padding(.horizontal, SemanticTokens.spacingSM)
        .frame(height: 28)
        .background(SemanticTokens.chromeBarBackground)
    }

    private var tabPicker: some View {
        HStack(spacing: 2) {
            ForEach(ChangePreviewDrawerTab.allCases) { tab in
                let isSelected = activeTab == tab
                let countSuffix = tab == .sql
                    ? (state.changePreviewPlan.map { " (\($0.previewSql.count))" } ?? "")
                    : " (\(state.editDraft.affectedRowCount)行)"
                Button {
                    activeTab = tab
                } label: {
                    Text(verbatim: "\(tab.rawValue)\(countSuffix)")
                        .font(.system(size: 11, weight: isSelected ? .semibold : .regular))
                        .foregroundStyle(isSelected ? SemanticTokens.onAccentForeground : SemanticTokens.secondaryText)
                        .padding(.horizontal, 8)
                        .frame(height: 20)
                        .background(
                            isSelected ? SemanticTokens.interactiveAccent : Color.clear,
                            in: RoundedRectangle(cornerRadius: 4)
                        )
                }
                .buttonStyle(.plain)
            }
        }
        .padding(2)
        .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 5))
    }

    private var targetIdentitySummary: some View {
        let path = if let schema = state.target.schema, !schema.isEmpty {
            "\(profile.environmentTag.name) · \(state.target.database).\(schema).\(state.target.objectName)"
        } else {
            "\(profile.environmentTag.name) · \(state.target.database).\(state.target.objectName)"
        }
        return HStack(spacing: 6) {
            Text(verbatim: path)
                .font(.system(size: 11, weight: .medium, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
                .lineLimit(1)
            Text("· 提交前零写锁")
                .font(.system(size: 10.5))
                .foregroundStyle(SemanticTokens.tertiaryText)
                .lineLimit(1)
        }
    }

    private var sqlHeaderControls: some View {
        let renderedSql = currentSqlText
        return HStack(spacing: 6) {
            Picker("", selection: $sqlRenderMode) {
                ForEach(SqlPreviewRenderMode.allCases) { mode in
                    Text(mode.rawValue).tag(mode)
                }
            }
            .pickerStyle(.segmented)
            .controlSize(.mini)
            .frame(width: 116)

            Button {
                if !renderedSql.isEmpty {
                    onCopySql(renderedSql)
                }
            } label: {
                HStack(spacing: 3) {
                    Image(systemName: "doc.on.doc")
                        .font(.system(size: 10))
                    Text("复制 SQL")
                        .font(.system(size: 11))
                }
                .padding(.horizontal, 6)
                .frame(height: 20)
            }
            .buttonStyle(.bordered)
            .controlSize(.mini)
            .disabled(renderedSql.isEmpty)

            Button {
                if !renderedSql.isEmpty {
                    onOpenInSqlTab(renderedSql)
                }
            } label: {
                HStack(spacing: 3) {
                    Image(systemName: "arrow.up.forward.square")
                        .font(.system(size: 10))
                    Text("发到 SQL 标签")
                        .font(.system(size: 11))
                }
                .padding(.horizontal, 6)
                .frame(height: 20)
            }
            .buttonStyle(.bordered)
            .controlSize(.mini)
            .disabled(renderedSql.isEmpty)
        }
    }

    private var currentSqlText: String {
        guard let plan = state.changePreviewPlan else { return "" }
        return RowChangeSqlPreviewFormatter.renderSql(
            plan: plan,
            dialect: profile.dialect,
            mode: sqlRenderMode
        )
    }

    @ViewBuilder
    private var contentBody: some View {
        switch activeTab {
        case .sql:
            sqlPreviewBody
        case .diff:
            TableChangePreviewDiffList(
                state: state,
                onLocateGridRow: onLocateGridRow,
                onRevertUpdatedCell: onRevertUpdatedCell,
                onToggleDeleteRow: onToggleDeleteRow,
                onRemoveInsertedRow: onRemoveInsertedRow
            )
        }
    }
}

private extension TableChangePreviewDrawer {
    @ViewBuilder
    var sqlPreviewBody: some View {
        if state.isRefreshingChangePreview, state.changePreviewPlan == nil {
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("正在生成 SQL 预览…")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let err = state.changePreviewError {
            HStack(spacing: 8) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(SemanticTokens.warningAccent)
                Text(err)
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.primaryText)
                    .textSelection(.enabled)
                Spacer()
            }
            .padding(SemanticTokens.spacingMD)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        } else if let plan = state.changePreviewPlan {
            VStack(alignment: .leading, spacing: 4) {
                let sqlText = RowChangeSqlPreviewFormatter.renderSql(
                    plan: plan,
                    dialect: profile.dialect,
                    mode: sqlRenderMode
                )
                ScrollView {
                    Text(RowChangeSqlPreviewFormatter.highlightedSql(sqlText, dialect: profile.dialect))
                        .id(colorScheme)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(SemanticTokens.spacingSM)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)

                let noteText = sqlRenderMode == .readableValues
                    ? "注：上方为可读值预览；实际提交在独立短事务内使用强类型参数绑定，并按主键 FOR UPDATE 复核整行已加载列。"
                    : "注：上方为引擎生成的参数化模板；实际提交在独立短事务内按主键 FOR UPDATE 复核整行已加载列。"
                Text(noteText)
                    .font(.system(size: 10.5))
                    .foregroundStyle(SemanticTokens.tertiaryText)
                    .padding(.horizontal, SemanticTokens.spacingSM)
                    .padding(.bottom, 5)
            }
        } else {
            Text("暂无待预览的 SQL 变更。")
                .font(.caption)
                .foregroundStyle(SemanticTokens.secondaryText)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}
