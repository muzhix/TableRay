import SwiftUI

/// Unified flat semantic bottom footer action cluster for `结构` and `索引` subviews,
/// anchoring `TableDdlPreviewPopoverView` on the `{} DDL 预览` button with in-place tiered apply
/// (`docs/schema-apply-and-ddl-preview-redesign.md §4`).
public struct TableSchemaFooterActions: View {
    public let state: TableTabDocumentState
    public let profile: AppConnectionProfile
    public let capabilityMatrix: AppCapabilityMatrix?
    public let isCompact: Bool
    public let canDeleteSelected: Bool
    public let deleteHelpText: String
    public let onAddColumn: () -> Void
    public let onAddIndex: () -> Void
    public let onDeleteSelected: () -> Void
    public let onUndoSchemaDraft: () -> Void
    public let onDiscardSchemaDraft: () -> Void
    public let onSubmitDirectDdl: () -> Void
    public let ddlPreviewActions: SchemaDdlPreviewActions?

    private var environmentName: String {
        profile.environmentTag.name
    }

    private var safetyProfile: AppSafetyProfile {
        profile.safetyProfile
    }

    private var ddlPreviewPopoverBinding: Binding<Bool> {
        Binding(
            get: { state.isDdlPreviewPopoverOpen && state.schemaDraft.hasChanges },
            set: { ddlPreviewActions?.onSetOpen($0) }
        )
    }

    private var allowsDdlDrafting: Bool {
        if let matrix = capabilityMatrix {
            return matrix.singleTableDdl.allowsDdlDraft
        }
        return safetyProfile != .readOnlyGuard
    }

    public var body: some View {
        HStack(spacing: 5) {
            if allowsDdlDrafting {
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
            isOpen: state.isDdlPreviewPopoverOpen,
            helpText: "查看变更 DDL 预览气泡（点击外部或按 Esc 即关闭，⌘⇧P）"
        ) {
            ddlPreviewActions?.onSetOpen(!state.isDdlPreviewPopoverOpen)
        }
        .popover(isPresented: ddlPreviewPopoverBinding, arrowEdge: .top) {
            if let ddlPreviewActions {
                TableDdlPreviewPopoverView(
                    state: state,
                    profile: profile,
                    actions: ddlPreviewActions
                )
            }
        }
    }

    @ViewBuilder
    private var primaryActionButton: some View {
        let eligibility = state.ddlPreviewPlan?.eligibility ?? .confirmRequired
        let isHighRisk = state.ddlPreviewPlan?.overallRisk == .high
        switch eligibility {
        case .directLowRisk:
            if safetyProfile == .protected {
                TableFooterPrimaryActionButton(
                    title: isCompact ? "审查提交" : "审查并提交",
                    iconName: "shield.lefthalf.filled",
                    tone: .warning,
                    isBusy: state.isApplyingDdl,
                    busyTitle: "执行中…",
                    helpText: "受保护环境「\(environmentName)」：在 DDL 预览气泡内核对库名后执行 (⌘↵)"
                ) {
                    ddlPreviewActions?.onSetOpen(true)
                }
            } else {
                TableFooterPrimaryActionButton(
                    title: isCompact ? "提交" : "提交修改",
                    iconName: "checkmark.circle.fill",
                    tone: .success,
                    isBusy: state.isApplyingDdl,
                    busyTitle: "执行中…",
                    helpText: "直接原位执行低风险结构变更到「\(environmentName)」 (⌘↵)",
                    action: onSubmitDirectDdl
                )
            }
        case .confirmRequired:
            TableFooterPrimaryActionButton(
                title: isCompact ? "审查提交" : "审查并提交",
                iconName: "shield.lefthalf.filled",
                tone: isHighRisk ? .danger : .warning,
                isBusy: state.isApplyingDdl,
                busyTitle: "执行中…",
                helpText: "包含中/高风险结构变更：展开 DDL 预览气泡核对并勾选确认后原位执行 (⌘↵)"
            ) {
                ddlPreviewActions?.onSetOpen(true)
            }
        case .blockedByPolicy:
            EmptyView()
        }
    }
}
