import SwiftUI

/// Fixed-slot CRUD & transaction action bar mounted inside `TableBottomFooterView`
/// (`docs/row-commit-transaction-ux-design.md §3.2`).
struct TableBottomFooterEditActions: View {
    let state: TableTabDocumentState
    let environmentName: String
    let safetyProfile: AppSafetyProfile
    let isApplying: Bool
    let isCompact: Bool
    let onAppendInsertRow: (() -> Void)?
    let onDeleteSelectedRow: (() -> Void)?
    let onUndoDraft: (() -> Void)?
    let onDiscardAllDrafts: (() -> Void)?
    let onToggleSqlPreview: (() -> Void)?
    let onSubmitDraft: (() -> Void)?

    @State private var isDiscardConfirmPresented = false

    var body: some View {
        HStack(spacing: 5) {
            addAndDeleteButtons

            if state.editDraft.hasChanges {
                Divider().frame(height: 14)
                undoAndDiscardButtons
                sqlPreviewToggleButton
                commitPrimaryButton
            }
        }
    }

    private var addAndDeleteButtons: some View {
        HStack(spacing: 4) {
            if let onAppendInsertRow {
                Button(action: onAppendInsertRow) {
                    HStack(spacing: 3) {
                        Image(systemName: "plus")
                            .font(.system(size: 10.5, weight: .semibold))
                        if !state.editDraft.hasChanges {
                            Text("新增行")
                                .font(SemanticTokens.footerLabelFont)
                        }
                    }
                    .padding(.horizontal, state.editDraft.hasChanges ? 6 : 7)
                    .frame(height: 20)
                    .foregroundStyle(SemanticTokens.successAccent)
                    .background(
                        SemanticTokens.successAccent.opacity(0.11),
                        in: RoundedRectangle(cornerRadius: 4)
                    )
                }
                .buttonStyle(.plain)
                .help("在本地草稿中新增一行 (⌘⇧N)")
            }

            if let onDeleteSelectedRow {
                let canDelete = state.selectedRowIndex != nil
                Button(action: onDeleteSelectedRow) {
                    Image(systemName: "minus")
                        .font(.system(size: 10.5, weight: .semibold))
                        .frame(width: 22, height: 20)
                        .foregroundStyle(canDelete ? SemanticTokens.dangerAccent : SemanticTokens.tertiaryText)
                        .background(
                            canDelete ? SemanticTokens.dangerAccent.opacity(0.10) : Color.clear,
                            in: RoundedRectangle(cornerRadius: 4)
                        )
                }
                .buttonStyle(.plain)
                .disabled(!canDelete)
                .help("标记删除当前行或移除待新增行 (⌘⌫)")
            }
        }
    }

    private var undoAndDiscardButtons: some View {
        HStack(spacing: 4) {
            if let onUndoDraft {
                Button(action: onUndoDraft) {
                    HStack(spacing: 3) {
                        Image(systemName: "arrow.uturn.backward")
                            .font(.system(size: 10.5))
                        if !isCompact {
                            Text("撤销")
                                .font(SemanticTokens.footerLabelFont)
                        }
                    }
                    .padding(.horizontal, 6)
                    .frame(height: 20)
                    .foregroundStyle(
                        state.editDraft.canUndo ? SemanticTokens.primaryText : SemanticTokens.tertiaryText
                    )
                }
                .buttonStyle(.plain)
                .disabled(!state.editDraft.canUndo || isApplying)
                .help("撤销上一步本地草稿修改 (⌘Z)")
            }

            if let onDiscardAllDrafts {
                Button {
                    if state.editDraft.affectedRowCount >= 2 {
                        isDiscardConfirmPresented = true
                    } else {
                        onDiscardAllDrafts()
                    }
                } label: {
                    HStack(spacing: 3) {
                        Image(systemName: "xmark.circle")
                            .font(.system(size: 10.5))
                        if !isCompact {
                            Text("放弃")
                                .font(SemanticTokens.footerLabelFont)
                        }
                    }
                    .padding(.horizontal, 6)
                    .frame(height: 20)
                    .foregroundStyle(SemanticTokens.dangerAccent)
                    .background(
                        SemanticTokens.dangerAccent.opacity(0.08),
                        in: RoundedRectangle(cornerRadius: 4)
                    )
                }
                .buttonStyle(.plain)
                .disabled(isApplying)
                .popover(isPresented: $isDiscardConfirmPresented, arrowEdge: .top) {
                    discardConfirmPopover(onConfirm: onDiscardAllDrafts)
                }
                .help("放弃当前表全部本地暂存修改 (⌘⌥Z)")
            }
        }
    }

    private func discardConfirmPopover(onConfirm: @escaping () -> Void) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("放弃全部本地暂存修改？")
                .font(.callout.weight(.semibold))
            Text(state.editDraft.summaryText)
                .font(.caption)
                .foregroundStyle(SemanticTokens.secondaryText)
            HStack {
                Spacer()
                Button("取消") { isDiscardConfirmPresented = false }
                    .controlSize(.small)
                Button("确认放弃", role: .destructive) {
                    isDiscardConfirmPresented = false
                    onConfirm()
                }
                .buttonStyle(.borderedProminent)
                .tint(SemanticTokens.dangerAccent)
                .controlSize(.small)
            }
        }
        .padding(10)
        .frame(width: 260)
    }

    @ViewBuilder
    private var sqlPreviewToggleButton: some View {
        if let onToggleSqlPreview {
            let isOpen = state.isChangePreviewDrawerOpen
            Button(action: onToggleSqlPreview) {
                HStack(spacing: 3) {
                    Image(systemName: "doc.text.magnifyingglass")
                        .font(.system(size: 10.5))
                    Text("SQL 预览")
                        .font(SemanticTokens.footerLabelFont)
                }
                .padding(.horizontal, 7)
                .frame(height: 20)
                .foregroundStyle(isOpen ? Color.white : SemanticTokens.environmentDev)
                .background(
                    isOpen ? SemanticTokens.environmentDev : SemanticTokens.environmentDev.opacity(0.12),
                    in: RoundedRectangle(cornerRadius: 4)
                )
            }
            .buttonStyle(.plain)
            .help("展开/收起底部非模态 SQL 预览与变更明细抽屉 (⌘⇧P)")
        }
    }

    @ViewBuilder
    private var commitPrimaryButton: some View {
        if let onSubmitDraft {
            let isProtected = safetyProfile == .protected
            let buttonTint = isProtected ? SemanticTokens.warningAccent : SemanticTokens.successAccent
            let iconName = isProtected ? "shield.lefthalf.filled" : "checkmark.circle.fill"
            let labelText: String = if isProtected {
                isCompact ? "审查提交" : "审查并提交"
            } else {
                isCompact ? "提交" : "提交修改"
            }

            Button(action: onSubmitDraft) {
                HStack(spacing: 4) {
                    if isApplying {
                        ProgressView()
                            .controlSize(.mini)
                            .scaleEffect(0.75)
                        Text("提交中…")
                            .font(.system(size: 11, weight: .semibold))
                    } else {
                        Image(systemName: iconName)
                            .font(.system(size: 10.5, weight: .semibold))
                        Text(labelText)
                            .font(.system(size: 11, weight: .semibold))
                            .lineLimit(1)
                    }
                }
                .padding(.horizontal, 8)
                .frame(height: 21)
                .foregroundStyle(Color.white)
                .background(buttonTint, in: RoundedRectangle(cornerRadius: 4))
            }
            .buttonStyle(.plain)
            .disabled(isApplying)
            .help(
                isProtected
                    ? "受保护环境「\(environmentName)」：打开二次目标核对后短事务提交 (⌘↵)"
                    : "在独立短事务内复核并提交修改到「\(environmentName)」 (⌘↵)"
            )
        }
    }
}
