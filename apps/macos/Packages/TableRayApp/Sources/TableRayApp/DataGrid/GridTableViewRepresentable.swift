import AppKit
import SwiftUI

/// High-density AppKit `NSTableView` wrapper implementing all 4 `ADR-0009` optimizations plus
/// fixed row-number gutter, unified existing+inserted rows, inline cell editing, and lossless copy.
public struct GridTableViewRepresentable: NSViewRepresentable {
    public let columns: [AppColumnMeta]
    public let rows: [AppTypedRow]
    public let selectedRowIndex: Int?
    public let selectedColumnIndex: Int
    public let focusRestoreToken: UInt64
    public let scrollToSelectionToken: UInt64
    public let pageOffset: UInt64
    public let showRowNumbers: Bool
    public let hiddenColumns: Set<String>
    public let savedColumnWidths: [String: CGFloat]
    public let activeSort: AppSortSpec?
    public let gridFontSize: CGFloat
    public let rowHeight: CGFloat
    public let editDraft: TableEditDraft?
    public let editCapability: AppTableEditCapability?
    public let onSelectCell: (Int, Int) -> Void
    public let onSpacePressed: () -> Void
    public let onEscapePressed: () -> Void
    public let onColumnHeaderClick: ((String) -> Void)?
    public let onColumnWidthChanged: ((String, CGFloat) -> Void)?
    public let onSelectionIndexesChanged: ((Set<Int>) -> Void)?
    public let onCopyCell: ((Int, Int) -> Void)?
    public let onCopyRowAsJson: ((Int) -> Void)?
    public let onCopyRowsAs: (([Int], AppCopyAsFormat) -> Void)?
    public let canCopyAsSqlUpdate: Bool
    public let onFilterByCellValue: ((String, AppTypedValue) -> Void)?
    public let onEditCell: ((Int, Int) -> Void)?
    public let onCommitInlineValue: ((Int, Int, AppTypedValue?) -> Void)?
    public let onSetNullCell: ((Int, Int) -> Void)?
    public let onSetEmptyCell: ((Int, Int) -> Void)?
    public let onSetDefaultCell: ((Int, Int) -> Void)?
    public let onRevertCell: ((Int, Int) -> Void)?
    public let onToggleDeleteRow: ((Int) -> Void)?
    public let onRemoveInsertedRow: ((Int) -> Void)?
    public let onDuplicateRow: ((Int) -> Void)?
    public let onAppendInsertRow: (() -> Void)?
    public let onPasteTsv: ((String) -> Void)?
    public let onUndoDraft: (() -> Void)?

    public init(
        columns: [AppColumnMeta],
        rows: [AppTypedRow],
        selectedRowIndex: Int?,
        selectedColumnIndex: Int = 0,
        focusRestoreToken: UInt64,
        scrollToSelectionToken: UInt64 = 0,
        pageOffset: UInt64 = 0,
        showRowNumbers: Bool = true,
        hiddenColumns: Set<String> = [],
        savedColumnWidths: [String: CGFloat] = [:],
        activeSort: AppSortSpec? = nil,
        gridFontSize: CGFloat = 12,
        rowHeight: CGFloat = SemanticTokens.defaultGridRowHeight,
        editDraft: TableEditDraft? = nil,
        editCapability: AppTableEditCapability? = nil,
        onSelectCell: @escaping (Int, Int) -> Void,
        onSpacePressed: @escaping () -> Void,
        onEscapePressed: @escaping () -> Void,
        onColumnHeaderClick: ((String) -> Void)? = nil,
        onColumnWidthChanged: ((String, CGFloat) -> Void)? = nil,
        onSelectionIndexesChanged: ((Set<Int>) -> Void)? = nil,
        onCopyCell: ((Int, Int) -> Void)? = nil,
        onCopyRowAsJson: ((Int) -> Void)? = nil,
        onCopyRowsAs: (([Int], AppCopyAsFormat) -> Void)? = nil,
        canCopyAsSqlUpdate: Bool = false,
        onFilterByCellValue: ((String, AppTypedValue) -> Void)? = nil,
        onEditCell: ((Int, Int) -> Void)? = nil,
        onCommitInlineValue: ((Int, Int, AppTypedValue?) -> Void)? = nil,
        onSetNullCell: ((Int, Int) -> Void)? = nil,
        onSetEmptyCell: ((Int, Int) -> Void)? = nil,
        onSetDefaultCell: ((Int, Int) -> Void)? = nil,
        onRevertCell: ((Int, Int) -> Void)? = nil,
        onToggleDeleteRow: ((Int) -> Void)? = nil,
        onRemoveInsertedRow: ((Int) -> Void)? = nil,
        onDuplicateRow: ((Int) -> Void)? = nil,
        onAppendInsertRow: (() -> Void)? = nil,
        onPasteTsv: ((String) -> Void)? = nil,
        onUndoDraft: (() -> Void)? = nil
    ) {
        self.columns = columns
        self.rows = rows
        self.selectedRowIndex = selectedRowIndex
        self.selectedColumnIndex = selectedColumnIndex
        self.focusRestoreToken = focusRestoreToken
        self.scrollToSelectionToken = scrollToSelectionToken
        self.pageOffset = pageOffset
        self.showRowNumbers = showRowNumbers
        self.hiddenColumns = hiddenColumns
        self.savedColumnWidths = savedColumnWidths
        self.activeSort = activeSort
        self.gridFontSize = gridFontSize
        self.rowHeight = rowHeight
        self.editDraft = editDraft
        self.editCapability = editCapability
        self.onSelectCell = onSelectCell
        self.onSpacePressed = onSpacePressed
        self.onEscapePressed = onEscapePressed
        self.onColumnHeaderClick = onColumnHeaderClick
        self.onColumnWidthChanged = onColumnWidthChanged
        self.onSelectionIndexesChanged = onSelectionIndexesChanged
        self.onCopyCell = onCopyCell
        self.onCopyRowAsJson = onCopyRowAsJson
        self.onCopyRowsAs = onCopyRowsAs
        self.canCopyAsSqlUpdate = canCopyAsSqlUpdate
        self.onFilterByCellValue = onFilterByCellValue
        self.onEditCell = onEditCell
        self.onCommitInlineValue = onCommitInlineValue
        self.onSetNullCell = onSetNullCell
        self.onSetEmptyCell = onSetEmptyCell
        self.onSetDefaultCell = onSetDefaultCell
        self.onRevertCell = onRevertCell
        self.onToggleDeleteRow = onToggleDeleteRow
        self.onRemoveInsertedRow = onRemoveInsertedRow
        self.onDuplicateRow = onDuplicateRow
        self.onAppendInsertRow = onAppendInsertRow
        self.onPasteTsv = onPasteTsv
        self.onUndoDraft = onUndoDraft
    }

    public func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    public func makeNSView(context: Context) -> NSScrollView {
        let scrollView = NSScrollView()
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.borderType = .noBorder
        scrollView.wantsLayer = true

        let tableView = TableRayGridTableView()
        tableView.wantsLayer = true
        tableView.style = .plain
        tableView.rowHeight = rowHeight
        tableView.usesAutomaticRowHeights = false
        tableView.usesAlternatingRowBackgroundColors = true
        tableView.allowsMultipleSelection = true
        tableView.columnAutoresizingStyle = .noColumnAutoresizing
        tableView.intercellSpacing = NSSize(width: 0, height: 0)
        tableView.gridColor = SemanticTokens.gridLineNSColor
        tableView.gridStyleMask = [.solidVerticalGridLineMask]
        tableView.dataSource = context.coordinator
        tableView.delegate = context.coordinator
        tableView.menu = context.coordinator.buildContextMenu()
        context.coordinator.bindCallbacks(on: tableView)

        scrollView.documentView = tableView
        context.coordinator.tableView = tableView
        context.coordinator.syncColumns(columns, rows: rows)
        context.coordinator.syncSortIndicator(activeSort)
        return scrollView
    }

    public func updateNSView(_ nsView: NSScrollView, context: Context) {
        context.coordinator.parent = self
        guard let tableView = context.coordinator.tableView else { return }
        context.coordinator.bindCallbacks(on: tableView)

        let totalRows = rows.count + (editDraft?.insertedRows.count ?? 0)
        let columnsChanged = context.coordinator.syncColumns(columns, rows: rows)
        let rowsChanged = context.coordinator.syncRowState(totalRowCount: totalRows, pageOffset: pageOffset)
        let fontChanged = context.coordinator.syncFontSize(gridFontSize)
        if abs(tableView.rowHeight - rowHeight) > 0.5 {
            tableView.rowHeight = rowHeight
            tableView.noteHeightOfRows(withIndexesChanged: IndexSet(integersIn: 0 ..< max(0, tableView.numberOfRows)))
        }
        let focusCellChanged = context.coordinator.syncFocusedCell(
            row: selectedRowIndex,
            col: selectedColumnIndex
        )
        let draftChanged = context.coordinator.syncEditDraft(editDraft)
        context.coordinator.syncSortIndicator(activeSort)

        if columnsChanged || rowsChanged || fontChanged {
            context.coordinator.finishActiveInlineEdit(commit: true)
            tableView.reloadData()
        } else if focusCellChanged || draftChanged {
            context.coordinator.reloadVisibleCellsPreservingInlineEditor()
        }

        let needsRowSelection = selectedRowIndex.map { idx in
            idx >= 0 && idx < totalRows && !tableView.selectedRowIndexes.contains(idx)
        } ?? false
        if needsRowSelection, let rowIdx = selectedRowIndex {
            context.coordinator.isProgrammaticSelection = true
            tableView.selectRowIndexes(IndexSet(integer: rowIdx), byExtendingSelection: false)
            context.coordinator.isProgrammaticSelection = false
        }

        if context.coordinator.lastScrollToken != scrollToSelectionToken {
            context.coordinator.lastScrollToken = scrollToSelectionToken
            context.coordinator.scrollSelectedCellIntoView()
        }

        if context.coordinator.lastFocusToken != focusRestoreToken {
            context.coordinator.lastFocusToken = focusRestoreToken
            nsView.window?.makeFirstResponder(tableView)
        }
    }
}
