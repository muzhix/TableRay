import SwiftUI

/// Unified single-row bottom footer for table document tabs across `数据 / 结构 / 索引`,
/// anchoring both read-only `DDL` and interactive `DDL 预览` popovers
/// (`docs/schema-apply-and-ddl-preview-redesign.md §4`).
public struct TableBottomFooterView: View {
    public let state: TableTabDocumentState
    public let profile: AppConnectionProfile
    public let capabilityMatrix: AppCapabilityMatrix?
    public let isApplying: Bool
    public let canDeleteSchemaSelection: Bool
    public let deleteSchemaHelpText: String
    public let onSelectSubView: (TableSubViewMode) -> Void
    public let onSetDdlPopoverOpen: (Bool) -> Void
    public let onRefreshSchemaForDdl: () -> Void
    public let onToggleFilter: () -> Void
    public let onToggleColumnVisibility: (String, Bool) -> Void
    public let onShowAllColumns: () -> Void
    public let onPrevPage: () -> Void
    public let onNextPage: () -> Void
    public let onRefresh: () -> Void
    public let onAppendInsertRow: (() -> Void)?
    public let onDeleteSelectedRow: (() -> Void)?
    public let onLocateFirstChange: (() -> Void)?
    public let onUndoDraft: (() -> Void)?
    public let onDiscardAllDrafts: (() -> Void)?
    public let onToggleSqlPreview: (() -> Void)?
    public let onSubmitDraft: (() -> Void)?
    public let onAddSchemaColumn: (() -> Void)?
    public let onAddSchemaIndex: (() -> Void)?
    public let onDeleteSchemaSelection: (() -> Void)?
    public let onLocateFirstSchemaChange: (() -> Void)?
    public let onUndoSchemaDraft: (() -> Void)?
    public let onDiscardSchemaDraft: (() -> Void)?
    public let onSubmitDirectDdl: (() -> Void)?
    public let ddlPreviewActions: SchemaDdlPreviewActions?
    public let onEditTableProperties: (() -> Void)?

    @State var isColumnPopoverPresented = false
    @State var columnSearchText = ""
    @State var footerWidth: CGFloat = 1000

    private var environmentName: String {
        profile.environmentTag.name
    }

    private var safetyProfile: AppSafetyProfile {
        profile.safetyProfile
    }

    var isCompactLayout: Bool {
        footerWidth > 0 && footerWidth < 900
    }

    var isVeryCompactLayout: Bool {
        footerWidth > 0 && footerWidth < 740
    }

    private var ddlPopoverBinding: Binding<Bool> {
        Binding(
            get: { state.isDdlPopoverOpen },
            set: { onSetDdlPopoverOpen($0) }
        )
    }

    public var body: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            subViewAndDdlControls
            Divider().frame(height: 14)
            footerMetrics
            Spacer(minLength: 4)
            rightSideControls
        }
        .padding(.horizontal, SemanticTokens.spacingSM)
        .frame(height: SemanticTokens.bottomBarHeight)
        .background(SemanticTokens.subtleSurface)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { newWidth in
            footerWidth = newWidth
        }
    }

    @ViewBuilder
    private var rightSideControls: some View {
        if state.subViewMode == .data {
            let allowsRowEdit = capabilityMatrix?.rowEdit.isExecutableOrVerifiable ?? (safetyProfile != .readOnlyGuard)
            if state.editCapability?.editable == true, allowsRowEdit {
                TableBottomFooterEditActions(
                    state: state,
                    environmentName: environmentName,
                    safetyProfile: safetyProfile,
                    isApplying: isApplying,
                    isCompact: isCompactLayout,
                    onAppendInsertRow: onAppendInsertRow,
                    onDeleteSelectedRow: onDeleteSelectedRow,
                    onUndoDraft: onUndoDraft,
                    onDiscardAllDrafts: onDiscardAllDrafts,
                    onToggleSqlPreview: onToggleSqlPreview,
                    onSubmitDraft: onSubmitDraft
                )
                Divider().frame(height: 14)
            }
            filterAndColumnButtons
            Divider().frame(height: 14)
            paginationAndRefreshButtons
        } else {
            TableSchemaFooterActions(
                state: state,
                profile: profile,
                capabilityMatrix: capabilityMatrix,
                isCompact: isCompactLayout,
                canDeleteSelected: canDeleteSchemaSelection,
                deleteHelpText: deleteSchemaHelpText,
                onAddColumn: { onAddSchemaColumn?() },
                onAddIndex: { onAddSchemaIndex?() },
                onDeleteSelected: { onDeleteSchemaSelection?() },
                onUndoSchemaDraft: { onUndoSchemaDraft?() },
                onDiscardSchemaDraft: { onDiscardSchemaDraft?() },
                onSubmitDirectDdl: { onSubmitDirectDdl?() },
                ddlPreviewActions: ddlPreviewActions
            )
            Divider().frame(height: 14)
            schemaFilterAndRefreshButtons
        }
    }

    private var subViewAndDdlControls: some View {
        HStack(spacing: 6) {
            HStack(spacing: 2) {
                ForEach(TableSubViewMode.allCases) { mode in
                    let isSelected = state.subViewMode == mode
                    Button {
                        onSelectSubView(mode)
                    } label: {
                        Text(mode.rawValue)
                            .font(.system(size: 11.5, weight: isSelected ? .semibold : .regular))
                            .foregroundStyle(
                                isSelected ? SemanticTokens.primaryText : SemanticTokens.secondaryText
                            )
                            .padding(.horizontal, 10)
                            .frame(height: 20)
                            .background(
                                isSelected ? SemanticTokens.elevatedCardSurface : Color.clear,
                                in: RoundedRectangle(cornerRadius: 4)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 4)
                                    .strokeBorder(
                                        isSelected ? SemanticTokens.borderSubtle : Color.clear,
                                        lineWidth: 0.5
                                    )
                            )
                            .shadow(
                                color: isSelected ? SemanticTokens.elevatedShadowColor : .clear,
                                radius: 1,
                                y: 0.5
                            )
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(2)
            .background(SemanticTokens.chromeBarBackground, in: RoundedRectangle(cornerRadius: 6))

            Button {
                onSetDdlPopoverOpen(!state.isDdlPopoverOpen)
            } label: {
                Text("DDL")
                    .font(.system(size: 11.5, weight: state.isDdlPopoverOpen ? .semibold : .medium))
                    .foregroundStyle(
                        state.isDdlPopoverOpen ? SemanticTokens.interactiveAccent : SemanticTokens.secondaryText
                    )
                    .padding(.horizontal, 9)
                    .frame(height: 22)
                    .background(
                        state.isDdlPopoverOpen
                            ? SemanticTokens.footerActionTintFill(.controlAccentColor)
                            : SemanticTokens.chromeBarBackground,
                        in: RoundedRectangle(cornerRadius: 5)
                    )
            }
            .buttonStyle(.plain)
            .help("查看当前表建表 DDL（点击外部或按 Esc 即关闭）")
            .popover(isPresented: ddlPopoverBinding, arrowEdge: .top) {
                TableDdlPopoverView(
                    snapshot: state.schemaSnapshot,
                    isLoading: state.isLoadingSchema,
                    loadError: state.schemaLoadError,
                    onRefresh: onRefreshSchemaForDdl,
                    onDismiss: { onSetDdlPopoverOpen(false) }
                )
            }
        }
    }
}
