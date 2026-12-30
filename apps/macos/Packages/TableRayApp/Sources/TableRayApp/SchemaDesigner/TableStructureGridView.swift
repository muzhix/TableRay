import SwiftUI

/// Slim SwiftUI host for the AppKit `NSTableView` `结构` grid (`docs/schema-views-unification-redesign.md §3`).
/// Removes the redundant top path bar and duplicate inspector so the column header aligns
/// identically with the `数据` grid.
public struct TableStructureGridView: View {
    public let state: TableTabDocumentState
    public let canEdit: Bool
    @Binding public var filterText: String
    public let isFilterVisible: Bool
    public let scrollToken: UInt64
    public let focusToken: UInt64
    public let onCloseFilter: () -> Void
    public let onRefresh: () -> Void
    public let onSelectCell: (Int, Int) -> Void
    public let onColumnWidthChanged: (String, CGFloat) -> Void
    public let onSpacePressed: () -> Void
    public let onEscapePressed: () -> Void
    public let onMutateDraft: ((inout TableSchemaDraftState) -> Void) -> Void
    public let onUndoDraft: () -> Void
    public let onDeleteSelected: () -> Void
    public let onAddColumn: () -> Void
    public let onEditTableProperties: () -> Void

    @State private var preferences = AppRuntime.shared.preferences

    public var body: some View {
        VStack(spacing: 0) {
            if isFilterVisible {
                TableSchemaFilterBar(
                    filterText: $filterText,
                    placeholder: "过滤列名、数据类型或注释…",
                    onClose: onCloseFilter
                )
                Divider()
            }
            gridContent
        }
        .background(SemanticTokens.textBackground)
    }

    @ViewBuilder
    private var gridContent: some View {
        if let err = state.schemaLoadError, state.schemaSnapshot == nil {
            VStack(spacing: 8) {
                Image(systemName: "exclamationmark.triangle")
                    .font(.title2)
                    .foregroundStyle(SemanticTokens.warningAccent)
                Text(err)
                    .font(.callout)
                    .foregroundStyle(SemanticTokens.secondaryText)
                Button("重试加载结构", action: onRefresh)
                    .controlSize(.small)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let snapshot = state.schemaSnapshot {
            StructureGridRepresentable(
                snapshot: snapshot,
                draft: state.schemaDraft,
                canEdit: canEdit,
                filterText: filterText,
                selectedRowIndex: state.selectedStructureRowIndex,
                selectedColumnIndex: state.selectedStructureColumnIndex,
                savedColumnWidths: state.columnWidths,
                gridFontSize: preferences.gridFontSize,
                rowHeight: preferences.gridRowDensity.rowHeight,
                scrollToSelectionToken: scrollToken,
                focusRestoreToken: focusToken,
                onSelectCell: onSelectCell,
                onColumnWidthChanged: onColumnWidthChanged,
                onSpacePressed: onSpacePressed,
                onEscapePressed: onEscapePressed,
                onMutateDraft: onMutateDraft,
                onUndoDraft: onUndoDraft,
                onDeleteSelected: onDeleteSelected,
                onAddColumn: onAddColumn,
                onEditTableProperties: onEditTableProperties
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            VStack(spacing: 8) {
                ProgressView()
                Text("正在从元数据目录采集表结构…")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}
