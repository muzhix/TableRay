import AppKit
import SwiftUI

/// Columns rendered inside the AppKit `NSTableView` `索引` grid (zero trailing action column).
enum IndexGridColumnId: String, CaseIterable {
    case rowNumber
    case name
    case columns
    case kind
    case method
    case status
    case comment

    var title: String {
        switch self {
        case .rowNumber: "#"
        case .name: "索引名"
        case .columns: "列与顺序"
        case .kind: "类型"
        case .method: "算法 / 方法"
        case .status: "状态 / 条件"
        case .comment: "注释"
        }
    }

    var defaultWidth: CGFloat {
        switch self {
        case .rowNumber: 48
        case .name: 196
        case .columns: 260
        case .kind: 100
        case .method: 100
        case .status: 168
        case .comment: 200
        }
    }

    var minWidth: CGFloat {
        switch self {
        case .rowNumber: 44
        case .kind, .method: 80
        default: 100
        }
    }

    var storageKey: String {
        "__idx_\(rawValue)"
    }
}

enum IndexGridRowModel: Equatable {
    case existing(AppIndexSchemaSpec)
    case added(AppDraftAddIndex)
}

/// High-density AppKit `NSTableView` for the `索引` subview, visually and behaviorally
/// unified with `数据` and `结构` grids (full-height zebra stripes, 1px vertical lines,
/// resizable columns, zero action column, cell-anchored `IndexColumnsPickerPopover`).
struct IndexGridRepresentable: NSViewRepresentable {
    let snapshot: AppTableSchemaSnapshot
    let draft: TableSchemaDraftState
    let canEdit: Bool
    let filterText: String
    let selectedRowIndex: Int?
    let selectedColumnIndex: Int
    let savedColumnWidths: [String: CGFloat]
    let gridFontSize: CGFloat
    let rowHeight: CGFloat
    let scrollToSelectionToken: UInt64
    let focusRestoreToken: UInt64
    let onSelectCell: (Int, Int) -> Void
    let onColumnWidthChanged: (String, CGFloat) -> Void
    let onSpacePressed: () -> Void
    let onEscapePressed: () -> Void
    let onMutateDraft: ((inout TableSchemaDraftState) -> Void) -> Void
    let onUndoDraft: () -> Void
    let onDeleteSelected: () -> Void
    let onAddIndex: () -> Void

    func makeCoordinator() -> IndexGridCoordinator {
        IndexGridCoordinator(parent: self)
    }

    func makeNSView(context: Context) -> NSScrollView {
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
        context.coordinator.setupColumnsIfNeeded()
        context.coordinator.syncData()
        return scrollView
    }

    func updateNSView(_: NSScrollView, context: Context) {
        context.coordinator.parent = self
        guard let tableView = context.coordinator.tableView else { return }
        if abs(tableView.rowHeight - rowHeight) > 0.5 {
            tableView.rowHeight = rowHeight
            tableView.noteHeightOfRows(withIndexesChanged: IndexSet(integersIn: 0 ..< max(0, tableView.numberOfRows)))
        }
        context.coordinator.syncFontSizeIfNeeded()
        context.coordinator.bindCallbacks(on: tableView)
        context.coordinator.syncData()
        context.coordinator.syncSelectionAndFocus()
    }
}
