import AppKit
import SwiftUI

/// Custom `NSTableView` subclass handling keyboard-first `Space` & `Esc` with IME safety.
@MainActor
final class TableRayGridTableView: NSTableView {
    var onSpacePressed: (() -> Void)?
    var onEscapePressed: (() -> Void)?

    override func keyDown(with event: NSEvent) {
        if let editor = currentEditor() as? NSTextView, editor.hasMarkedText() {
            super.keyDown(with: event)
            return
        }
        // Space key (keyCode 49) toggles Row Inspector ONLY when not editing a cell.
        if event.keyCode == 49, currentEditor() == nil {
            onSpacePressed?()
            return
        }
        // Escape key (keyCode 53) dismisses innermost layer cleanly.
        if event.keyCode == 53 {
            onEscapePressed?()
            return
        }
        super.keyDown(with: event)
    }
}

/// High-density AppKit `NSTableView` wrapper implementing all 4 `ADR-0009` optimizations:
/// fixed row height, layer-backed compositing, single-line view reuse, and visible-column culling.
public struct GridTableViewRepresentable: NSViewRepresentable {
    public let columns: [AppColumnMeta]
    public let rows: [AppTypedRow]
    public let selectedRowIndex: Int?
    public let focusRestoreToken: UInt64
    public let onSelectCell: (Int, Int) -> Void
    public let onSpacePressed: () -> Void
    public let onEscapePressed: () -> Void

    public init(
        columns: [AppColumnMeta],
        rows: [AppTypedRow],
        selectedRowIndex: Int?,
        focusRestoreToken: UInt64,
        onSelectCell: @escaping (Int, Int) -> Void,
        onSpacePressed: @escaping () -> Void,
        onEscapePressed: @escaping () -> Void
    ) {
        self.columns = columns
        self.rows = rows
        self.selectedRowIndex = selectedRowIndex
        self.focusRestoreToken = focusRestoreToken
        self.onSelectCell = onSelectCell
        self.onSpacePressed = onSpacePressed
        self.onEscapePressed = onEscapePressed
    }

    public func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    public func makeNSView(context: Context) -> NSScrollView {
        let scrollView = NSScrollView()
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.wantsLayer = true

        let tableView = TableRayGridTableView()
        tableView.wantsLayer = true
        tableView.rowHeight = SemanticTokens.comfortableRowHeight
        tableView.usesAutomaticRowHeights = false
        tableView.usesAlternatingRowBackgroundColors = true
        tableView.columnAutoresizingStyle = .noColumnAutoresizing
        tableView.intercellSpacing = NSSize(width: 4, height: 0)
        tableView.gridStyleMask = [.solidVerticalGridLineMask, .solidHorizontalGridLineMask]
        tableView.dataSource = context.coordinator
        tableView.delegate = context.coordinator
        tableView.onSpacePressed = onSpacePressed
        tableView.onEscapePressed = onEscapePressed

        scrollView.documentView = tableView
        context.coordinator.tableView = tableView
        context.coordinator.syncColumns(columns)
        return scrollView
    }

    public func updateNSView(_ nsView: NSScrollView, context: Context) {
        context.coordinator.parent = self
        guard let tableView = context.coordinator.tableView else { return }
        tableView.onSpacePressed = onSpacePressed
        tableView.onEscapePressed = onEscapePressed

        let columnsChanged = context.coordinator.syncColumns(columns)
        let rowsChanged = context.coordinator.syncRowCount(rows.count)
        if columnsChanged || rowsChanged {
            tableView.reloadData()
        }

        if let rowIdx = selectedRowIndex, rowIdx >= 0, rowIdx < rows.count, tableView.selectedRow != rowIdx {
            tableView.selectRowIndexes(IndexSet(integer: rowIdx), byExtendingSelection: false)
        }

        if context.coordinator.lastFocusToken != focusRestoreToken {
            context.coordinator.lastFocusToken = focusRestoreToken
            nsView.window?.makeFirstResponder(tableView)
        }
    }

    @MainActor
    public final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate {
        var parent: GridTableViewRepresentable
        weak var tableView: TableRayGridTableView?
        var lastFocusToken: UInt64 = 0
        private var currentColumnSignature: [String] = []
        private var currentRowCount: Int = 0

        init(parent: GridTableViewRepresentable) {
            self.parent = parent
        }

        @discardableResult
        func syncColumns(_ columns: [AppColumnMeta]) -> Bool {
            let signature = columns.map { "\($0.ordinal):\($0.name)" }
            guard signature != currentColumnSignature, let tableView else { return false }
            currentColumnSignature = signature

            for existing in tableView.tableColumns.reversed() {
                tableView.removeTableColumn(existing)
            }
            for col in columns {
                let tableCol = NSTableColumn(
                    identifier: NSUserInterfaceItemIdentifier("col_\(col.ordinal)")
                )
                tableCol.title = col.name
                tableCol.width = col.name.contains("json") || col.name.contains("note") ? 220 : 130
                tableCol.minWidth = 70
                tableView.addTableColumn(tableCol)
            }
            return true
        }

        @discardableResult
        func syncRowCount(_ newCount: Int) -> Bool {
            guard newCount != currentRowCount else { return false }
            currentRowCount = newCount
            return true
        }

        public func numberOfRows(in _: NSTableView) -> Int {
            parent.rows.count
        }

        public func tableView(
            _ tableView: NSTableView,
            viewFor tableColumn: NSTableColumn?,
            row: Int
        ) -> NSView? {
            guard let tableColumn, row >= 0, row < parent.rows.count else { return nil }
            let colIndex = tableView.column(withIdentifier: tableColumn.identifier)
            guard colIndex >= 0 else { return nil }

            // ADR-0009 Level-1 optimization: cull off-screen columns outside visibleRect + buffer.
            let colRect = tableView.rect(ofColumn: colIndex)
            let visibleX = tableView.visibleRect.insetBy(dx: -240, dy: 0)
            if !visibleX.isEmpty, !colRect.intersects(visibleX) {
                return nil
            }

            let cellId = NSUserInterfaceItemIdentifier("TableRayGridCell")
            let field: NSTextField
            if let reused = tableView.makeView(withIdentifier: cellId, owner: nil) as? NSTextField {
                field = reused
            } else {
                field = NSTextField(labelWithString: "")
                field.identifier = cellId
                field.lineBreakMode = .byTruncatingTail
                field.usesSingleLineMode = true
                field.maximumNumberOfLines = 1
            }

            let rowValues = parent.rows[row].values
            let value = colIndex < rowValues.count ? rowValues[colIndex] : .null
            let display = TypedValueFormatter.gridDisplay(for: value)
            field.stringValue = display.text
            field.font = display.isSentinel
                ? SemanticTokens.italicNullNSFont
                : SemanticTokens.monoCellNSFont
            field.textColor = display.isSentinel ? .tertiaryLabelColor : .labelColor
            field.alignment = display.isNumeric ? .right : .left
            return field
        }

        public func tableViewSelectionDidChange(_ notification: Notification) {
            guard let tableView = notification.object as? NSTableView else { return }
            let row = tableView.selectedRow
            if row >= 0 {
                let col = max(0, tableView.clickedColumn)
                parent.onSelectCell(row, col)
            }
        }
    }
}
