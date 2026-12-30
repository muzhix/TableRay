import AppKit
import SwiftUI

/// Streamlined 7-column layout for the AppKit `NSTableView` `结构` grid
/// (`docs/structure-grid-and-table-properties-design.md §5.1`).
enum StructureGridColumnId: String, CaseIterable {
    case rowNumber
    case name
    case dataType
    case notNull
    case defaultValue
    case extra
    case comment

    var title: String {
        switch self {
        case .rowNumber: "#"
        case .name: "列名"
        case .dataType: "数据类型"
        case .notNull: "非空"
        case .defaultValue: "默认值"
        case .extra: "附加属性"
        case .comment: "注释"
        }
    }

    var defaultWidth: CGFloat {
        switch self {
        case .rowNumber: 48
        case .name: 176
        case .dataType: 176
        case .notNull: 56
        case .defaultValue: 140
        case .extra: 140
        case .comment: 220
        }
    }

    var minWidth: CGFloat {
        switch self {
        case .rowNumber: 44
        case .notNull: 48
        default: 80
        }
    }

    var storageKey: String {
        "__struct_\(rawValue)"
    }
}

enum StructureGridRowModel: Equatable {
    case existing(AppColumnSchemaSpec)
    case added(AppDraftAddColumn)
}

/// High-density AppKit `NSTableView` for the `结构` subview, visually and behaviorally
/// unified with `GridTableViewRepresentable` (full-height zebra stripes, 1px vertical lines,
/// resizable columns, zero action column, single-cell inline editing).
struct StructureGridRepresentable: NSViewRepresentable {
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
    let onAddColumn: () -> Void
    let onEditTableProperties: () -> Void

    func makeCoordinator() -> StructureGridCoordinator {
        StructureGridCoordinator(parent: self)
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
