import SwiftUI

/// Unified flat semantic bottom footer action cluster for `结构` and `索引` subviews,
/// 100% aligned visually and structurally with `TableBottomFooterEditActions`
/// (`docs/schema-views-unification-redesign.md §5.2`).
public struct TableSchemaFooterActions: View {
    public let state: TableTabDocumentState
    public let environmentName: String
    public let safetyProfile: AppSafetyProfile
    public let isCompact: Bool
    public let canDeleteSelected: Bool
    public let deleteHelpText: String
    public let onAddColumn: () -> Void
    public let onAddIndex: () -> Void
    public let onDeleteSelected: () -> Void
    public let onUndoSchemaDraft: () -> Void
    public let onDiscardSchemaDraft: () -> Void
    public let onToggleDdlPreview: () -> Void
    public let onSubmitAllowedDdl: () -> Void
    public let onOpenDdlInSqlTab: () -> Void

    public var body: some View {
        HStack(spacing: 5) {
            if safetyProfile != .readOnlyGuard {
                addAndDeleteButtons
            }

            if state.schemaDraft.hasChanges {
                Divider().frame(height: 14)
                undoAndDiscardButtons
                ddlPreviewToggleButton
                primaryActionButton
            }
        }
    }

    private var addAndDeleteButtons: some View {
        HStack(spacing: 4) {
            if state.subViewMode == .structure {
                TableFooterAddButton(
                    title: "新增列",
                    compactIconOnly: state.schemaDraft.hasChanges,
                    helpText: "在本地结构草稿中新增一列 (⌘⇧N)",
                    action: onAddColumn
                )
            } else if state.subViewMode == .indexes {
                TableFooterAddButton(
                    title: "新增索引",
                    compactIconOnly: state.schemaDraft.hasChanges,
                    helpText: "在本地结构草稿中新增一条索引 (⌘⇧N)",
                    action: onAddIndex
                )
            }

            TableFooterDeleteButton(
                isEnabled: canDeleteSelected,
                helpText: deleteHelpText,
                action: onDeleteSelected
            )
        }
    }

    private var undoAndDiscardButtons: some View {
        HStack(spacing: 4) {
            TableFooterUndoButton(
                isEnabled: !state.schemaUndoStack.isEmpty && !state.isApplyingDdl,
                isCompact: isCompact,
                helpText: "撤销上一步结构草稿修改 (⌘Z)",
                action: onUndoSchemaDraft
            )

            TableFooterDiscardButton(
                changeCount: state.schemaDraft.totalChangeCount,
                summaryText: state.schemaDraft.summaryText,
                isDisabled: state.isApplyingDdl,
                isCompact: isCompact,
                helpText: "放弃当前表全部本地结构草稿 (⌘⌥Z)",
                onConfirmDiscard: onDiscardSchemaDraft
            )
        }
    }

    private var ddlPreviewToggleButton: some View {
        TableFooterPreviewButton(
            title: "DDL 预览",
            iconName: "curlybraces",
            isOpen: state.isDdlPreviewDrawerOpen,
            helpText: "展开/收起底部非模态 DDL 预览与变更明细抽屉 (⌘⇧P)",
            action: onToggleDdlPreview
        )
    }

    @ViewBuilder
    private var primaryActionButton: some View {
        let eligibility = state.ddlPreviewPlan?.eligibility ?? .planOnlyHighRisk
        switch eligibility {
        case .executableAllowed:
            if safetyProfile == .protected {
                TableFooterPrimaryActionButton(
                    title: isCompact ? "审查提交" : "审查并提交",
                    iconName: "shield.lefthalf.filled",
                    tint: SemanticTokens.warningAccent,
                    isBusy: state.isApplyingDdl,
                    busyTitle: "执行中…",
                    helpText: "受保护环境「\(environmentName)」：在抽屉内核对目标库名后执行白名单 DDL (⌘↵)",
                    action: onToggleDdlPreview
                )
            } else {
                TableFooterPrimaryActionButton(
                    title: isCompact ? "提交" : "提交修改",
                    iconName: "checkmark.circle.fill",
                    tint: SemanticTokens.successAccent,
                    isBusy: state.isApplyingDdl,
                    busyTitle: "执行中…",
                    helpText: "执行白名单结构变更到「\(environmentName)」 (⌘↵)",
                    action: onSubmitAllowedDdl
                )
            }
        case .planOnlyHighRisk:
            TableFooterPrimaryActionButton(
                title: isCompact ? "发 SQL" : "在 SQL 标签打开",
                iconName: "arrow.up.forward.square",
                tint: SemanticTokens.warningAccent,
                isBusy: false,
                busyTitle: "",
                helpText: "高风险结构变更：发送到独立 SQL 标签由人工审查执行",
                action: onOpenDdlInSqlTab
            )
        case .blockedByPolicy:
            EmptyView()
        }
    }
}
