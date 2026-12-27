import AppKit
import SwiftUI

/// Custom `NSTableView` subclass handling keyboard-first `Space`, `Esc`, and `⌘C` with IME safety.
@MainActor
final class TableRayGridTableView: NSTableView {
    var onSpacePressed: (() -> Void)?
    var onEscapePressed: (() -> Void)?
    var onCopyShortcut: (() -> Void)?
    var onPasteShortcut: ((String) -> Void)?
    var onUndoShortcut: (() -> Void)?
    var onReturnPressed: (() -> Void)?
    var onCellClicked: ((Int, Int) -> Void)?
    var onCellDoubleClicked: ((Int, Int) -> Void)?

    override func keyDown(with event: NSEvent) {
        if let editor = currentEditor() as? NSTextView, editor.hasMarkedText() {
            super.keyDown(with: event)
            return
        }
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if flags == .command, event.charactersIgnoringModifiers?.lowercased() == "c" {
            onCopyShortcut?()
            return
        }
        if flags == .command, event.charactersIgnoringModifiers?.lowercased() == "v" {
            if let text = NSPasteboard.general.string(forType: .string) {
                onPasteShortcut?(text)
            }
            return
        }
        if flags == .command, event.charactersIgnoringModifiers?.lowercased() == "z" {
            onUndoShortcut?()
            return
        }
        // Return (36) opens cell editor when editing is enabled on this grid.
        if event.keyCode == 36, currentEditor() == nil, let onReturnPressed {
            onReturnPressed()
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

    override func mouseDown(with event: NSEvent) {
        let localPoint = convert(event.locationInWindow, from: nil)
        let row = row(at: localPoint)
        let col = column(at: localPoint)
        super.mouseDown(with: event)
        if row >= 0, col >= 0 {
            onCellClicked?(row, col)
            if event.clickCount == 2 {
                onCellDoubleClicked?(row, col)
            }
        }
    }
}

/// Lightweight frame-laid-out cell view avoiding AutoLayout churn for `ADR-0009` 200-column scrolling.
@MainActor
final class TableRayGridCellView: NSTableCellView {
    let label = NSTextField(labelWithString: "")

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        label.lineBreakMode = .byTruncatingTail
        label.usesSingleLineMode = true
        label.maximumNumberOfLines = 1
        label.drawsBackground = false
        label.isBezeled = false
        label.isEditable = false
        label.isSelectable = false
        addSubview(label)
        textField = label
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        nil
    }

    override func layout() {
        super.layout()
        let textHeight = ceil(label.intrinsicContentSize.height)
        let yPos = max(0, floor((bounds.height - textHeight) / 2))
        label.frame = NSRect(x: 8, y: yPos, width: max(0, bounds.width - 16), height: textHeight)
    }

    func setFocusedCellHighlight(_ focused: Bool) {
        layer?.borderWidth = focused ? 1.5 : 0
        layer?.borderColor = focused ? SemanticTokens.gridSelectedCellBorderNSColor.cgColor : nil
        layer?.cornerRadius = focused ? 2 : 0
    }

    func applyDraftBadge(_ badge: DraftCellBadgeKind?) {
        switch badge {
        case .none:
            layer?.backgroundColor = nil
        case .added:
            layer?.backgroundColor = NSColor.systemGreen.withAlphaComponent(0.14).cgColor
        case .modified:
            layer?.backgroundColor = NSColor.systemBlue.withAlphaComponent(0.14).cgColor
        case .deleted:
            layer?.backgroundColor = NSColor.systemRed.withAlphaComponent(0.14).cgColor
        case .conflict:
            layer?.backgroundColor = NSColor.systemOrange.withAlphaComponent(0.22).cgColor
        }
    }
}

/// High-density AppKit `NSTableView` wrapper implementing all 4 `ADR-0009` optimizations plus
/// fixed row-number gutter, smart column widths, header-click sorting, and lossless cell copy.
public struct GridTableViewRepresentable: NSViewRepresentable {
    public let columns: [AppColumnMeta]
    public let rows: [AppTypedRow]
    public let selectedRowIndex: Int?
    public let selectedColumnIndex: Int
    public let focusRestoreToken: UInt64
    public let pageOffset: UInt64
    public let showRowNumbers: Bool
    public let hiddenColumns: Set<String>
    public let savedColumnWidths: [String: CGFloat]
    public let activeSort: AppSortSpec?
    public let gridFontSize: CGFloat
    public let editDraft: TableEditDraft?
    public let onSelectCell: (Int, Int) -> Void
    public let onSpacePressed: () -> Void
    public let onEscapePressed: () -> Void
    public let onColumnHeaderClick: ((String) -> Void)?
    public let onColumnWidthChanged: ((String, CGFloat) -> Void)?
    public let onCopyCell: ((Int, Int) -> Void)?
    public let onCopyRowAsJson: ((Int) -> Void)?
    public let onFilterByCellValue: ((String, AppTypedValue) -> Void)?
    public let onEditCell: ((Int, Int) -> Void)?
    public let onSetNullCell: ((Int, Int) -> Void)?
    public let onSetEmptyCell: ((Int, Int) -> Void)?
    public let onRevertCell: ((Int, Int) -> Void)?
    public let onToggleDeleteRow: ((Int) -> Void)?
    public let onPasteTsv: ((String) -> Void)?
    public let onUndoDraft: (() -> Void)?

    public init(
        columns: [AppColumnMeta],
        rows: [AppTypedRow],
        selectedRowIndex: Int?,
        selectedColumnIndex: Int = 0,
        focusRestoreToken: UInt64,
        pageOffset: UInt64 = 0,
        showRowNumbers: Bool = true,
        hiddenColumns: Set<String> = [],
        savedColumnWidths: [String: CGFloat] = [:],
        activeSort: AppSortSpec? = nil,
        gridFontSize: CGFloat = 12,
        editDraft: TableEditDraft? = nil,
        onSelectCell: @escaping (Int, Int) -> Void,
        onSpacePressed: @escaping () -> Void,
        onEscapePressed: @escaping () -> Void,
        onColumnHeaderClick: ((String) -> Void)? = nil,
        onColumnWidthChanged: ((String, CGFloat) -> Void)? = nil,
        onCopyCell: ((Int, Int) -> Void)? = nil,
        onCopyRowAsJson: ((Int) -> Void)? = nil,
        onFilterByCellValue: ((String, AppTypedValue) -> Void)? = nil,
        onEditCell: ((Int, Int) -> Void)? = nil,
        onSetNullCell: ((Int, Int) -> Void)? = nil,
        onSetEmptyCell: ((Int, Int) -> Void)? = nil,
        onRevertCell: ((Int, Int) -> Void)? = nil,
        onToggleDeleteRow: ((Int) -> Void)? = nil,
        onPasteTsv: ((String) -> Void)? = nil,
        onUndoDraft: (() -> Void)? = nil
    ) {
        self.columns = columns
        self.rows = rows
        self.selectedRowIndex = selectedRowIndex
        self.selectedColumnIndex = selectedColumnIndex
        self.focusRestoreToken = focusRestoreToken
        self.pageOffset = pageOffset
        self.showRowNumbers = showRowNumbers
        self.hiddenColumns = hiddenColumns
        self.savedColumnWidths = savedColumnWidths
        self.activeSort = activeSort
        self.gridFontSize = gridFontSize
        self.editDraft = editDraft
        self.onSelectCell = onSelectCell
        self.onSpacePressed = onSpacePressed
        self.onEscapePressed = onEscapePressed
        self.onColumnHeaderClick = onColumnHeaderClick
        self.onColumnWidthChanged = onColumnWidthChanged
        self.onCopyCell = onCopyCell
        self.onCopyRowAsJson = onCopyRowAsJson
        self.onFilterByCellValue = onFilterByCellValue
        self.onEditCell = onEditCell
        self.onSetNullCell = onSetNullCell
        self.onSetEmptyCell = onSetEmptyCell
        self.onRevertCell = onRevertCell
        self.onToggleDeleteRow = onToggleDeleteRow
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
        context.coordinator.syncColumns(columns, rows: rows)
        context.coordinator.syncSortIndicator(activeSort)
        return scrollView
    }

    public func updateNSView(_ nsView: NSScrollView, context: Context) {
        context.coordinator.parent = self
        guard let tableView = context.coordinator.tableView else { return }
        context.coordinator.bindCallbacks(on: tableView)

        let columnsChanged = context.coordinator.syncColumns(columns, rows: rows)
        let rowsChanged = context.coordinator.syncRowState(rows: rows, pageOffset: pageOffset)
        let fontChanged = context.coordinator.syncFontSize(gridFontSize)
        let focusCellChanged = context.coordinator.syncFocusedCell(
            row: selectedRowIndex,
            col: selectedColumnIndex
        )
        let draftChanged = context.coordinator.syncEditDraft(editDraft)
        context.coordinator.syncSortIndicator(activeSort)

        if columnsChanged || rowsChanged || fontChanged {
            tableView.reloadData()
        } else if focusCellChanged || draftChanged {
            let visibleRows = tableView.rows(in: tableView.visibleRect)
            if visibleRows.length > 0 {
                let rowSet = IndexSet(integersIn: visibleRows.location ..< NSMaxRange(visibleRows))
                let colSet = IndexSet(integersIn: 0 ..< tableView.numberOfColumns)
                tableView.reloadData(forRowIndexes: rowSet, columnIndexes: colSet)
            }
        }

        if let rowIdx = selectedRowIndex, rowIdx >= 0, rowIdx < rows.count, tableView.selectedRow != rowIdx {
            tableView.selectRowIndexes(IndexSet(integer: rowIdx), byExtendingSelection: false)
        }

        if context.coordinator.lastFocusToken != focusRestoreToken {
            context.coordinator.lastFocusToken = focusRestoreToken
            nsView.window?.makeFirstResponder(tableView)
        }
    }
}
