import AppKit
import SwiftUI

/// Columns rendered inside the AppKit `NSTableView` `结构` grid (zero trailing action column).
enum StructureGridColumnId: String, CaseIterable {
    case rowNumber
    case name
    case dataType
    case nullable
    case defaultValue
    case extra
    case charsetCollation
    case foreignKey
    case comment

    var title: String {
        switch self {
        case .rowNumber: "#"
        case .name: "列名"
        case .dataType: "数据类型"
        case .nullable: "可空"
        case .defaultValue: "默认值"
        case .extra: "附加属性"
        case .charsetCollation: "字符集 / 排序规则"
        case .foreignKey: "外键"
        case .comment: "注释"
        }
    }

    var defaultWidth: CGFloat {
        switch self {
        case .rowNumber: 48
        case .name: 156
        case .dataType: 164
        case .nullable: 76
        case .defaultValue: 132
        case .extra: 128
        case .charsetCollation: 186
        case .foreignKey: 120
        case .comment: 180
        }
    }

    var minWidth: CGFloat {
        switch self {
        case .rowNumber: 44
        case .nullable: 64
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
        tableView.rowHeight = SemanticTokens.defaultGridRowHeight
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
        context.coordinator.bindCallbacks(on: tableView)
        context.coordinator.syncData()
        context.coordinator.syncSelectionAndFocus()
    }
}
