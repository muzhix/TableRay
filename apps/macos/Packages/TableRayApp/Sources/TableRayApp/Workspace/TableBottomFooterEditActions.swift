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
                TableFooterAddButton(
                    title: "新增行",
                    compactIconOnly: state.editDraft.hasChanges,
                    helpText: "在本地草稿中新增一行 (⌘⇧N)",
                    action: onAppendInsertRow
                )
            }

            if let onDeleteSelectedRow {
                TableFooterDeleteButton(
                    isEnabled: state.selectedRowIndex != nil,
                    helpText: "标记删除当前行或移除待新增行 (⌘⌫)",
                    action: onDeleteSelectedRow
                )
            }
        }
    }

    private var undoAndDiscardButtons: some View {
        HStack(spacing: 4) {
            if let onUndoDraft {
                TableFooterUndoButton(
                    isEnabled: state.editDraft.canUndo && !isApplying,
                    isCompact: isCompact,
                    helpText: "撤销上一步本地草稿修改 (⌘Z)",
                    action: onUndoDraft
                )
            }

            if let onDiscardAllDrafts {
                TableFooterDiscardButton(
                    changeCount: state.editDraft.affectedRowCount,
                    summaryText: state.editDraft.summaryText,
                    isDisabled: isApplying,
                    isCompact: isCompact,
                    helpText: "放弃当前表全部本地暂存修改 (⌘⌥Z)",
                    onConfirmDiscard: onDiscardAllDrafts
                )
            }
        }
    }

    @ViewBuilder
    private var sqlPreviewToggleButton: some View {
        if let onToggleSqlPreview {
            TableFooterPreviewButton(
                title: "SQL 预览",
                iconName: "doc.text.magnifyingglass",
                isOpen: state.isChangePreviewDrawerOpen,
                helpText: "展开/收起底部非模态 SQL 预览与变更明细抽屉 (⌘⇧P)",
                action: onToggleSqlPreview
            )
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

            TableFooterPrimaryActionButton(
                title: labelText,
                iconName: iconName,
                tint: buttonTint,
                isBusy: isApplying,
                busyTitle: "提交中…",
                helpText: isProtected
                    ? "受保护环境「\(environmentName)」：打开二次目标核对后短事务提交 (⌘↵)"
                    : "在独立短事务内复核并提交修改到「\(environmentName)」 (⌘↵)",
                action: onSubmitDraft
            )
        }
    }
}
