import AppKit

/// Custom `NSTableView` subclass handling keyboard-first navigation, inline edit entry,
/// `Space`, `Esc`, `Tab`, `⌘C`/`⌘V`/`⌘Z`/`⌘⌫`, with strict IME safety (`DESIGN.md §6.2`).
@MainActor
final class TableRayGridTableView: NSTableView {
    var onSpacePressed: (() -> Void)?
    var onEscapePressed: (() -> Void)?
    var onCopyShortcut: (() -> Void)?
    var onPasteShortcut: ((String) -> Void)?
    var onUndoShortcut: (() -> Void)?
    var onDeleteRowShortcut: (() -> Void)?
    var onReturnPressed: ((Bool) -> Void)?
    var onTabPressed: ((Bool) -> Void)?
    var onHorizontalArrow: ((Int) -> Void)?
    var onPrintableCharTyped: ((String) -> Void)?
    var onCellClicked: ((Int, Int) -> Void)?
    var onCellClickedAtPoint: ((Int, Int, NSPoint) -> Void)?
    var onCellDoubleClicked: ((Int, Int) -> Void)?

    var isGridEmphasized: Bool {
        guard let window, window.isKeyWindow,
              let responder = window.firstResponder as? NSView
        else { return false }
        return responder === self || responder.isDescendant(of: self)
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
    }

    override func keyDown(with event: NSEvent) {
        if let editor = currentEditor() as? NSTextView, editor.hasMarkedText() {
            super.keyDown(with: event)
            return
        }
        if currentEditor() != nil {
            super.keyDown(with: event)
            return
        }

        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if handleCommandShortcuts(event: event, flags: flags) {
            return
        }
        if handleNavigationAndEditKeys(event: event, flags: flags) {
            return
        }
        if handleDirectTypeEntry(event: event, flags: flags) {
            return
        }
        super.keyDown(with: event)
    }

    private func handleCommandShortcuts(event: NSEvent, flags: NSEvent.ModifierFlags) -> Bool {
        guard flags == .command else { return false }
        let key = event.charactersIgnoringModifiers?.lowercased()
        if key == "c" {
            onCopyShortcut?()
            return true
        }
        if key == "v" {
            if let text = NSPasteboard.general.string(forType: .string) {
                onPasteShortcut?(text)
            }
            return true
        }
        if key == "z" {
            onUndoShortcut?()
            return true
        }
        if event.keyCode == 51 {
            onDeleteRowShortcut?()
            return true
        }
        return false
    }

    private func handleNavigationAndEditKeys(event: NSEvent, flags: NSEvent.ModifierFlags) -> Bool {
        if event.keyCode == 36 || event.keyCode == 76, let onReturnPressed {
            onReturnPressed(flags.contains(.shift))
            return true
        }
        if event.keyCode == 48, let onTabPressed {
            onTabPressed(flags.contains(.shift))
            return true
        }
        if event.keyCode == 123, flags.isEmpty, let onHorizontalArrow {
            onHorizontalArrow(-1)
            return true
        }
        if event.keyCode == 124, flags.isEmpty, let onHorizontalArrow {
            onHorizontalArrow(1)
            return true
        }
        if event.keyCode == 49, flags.isEmpty {
            onSpacePressed?()
            return true
        }
        if event.keyCode == 53 {
            onEscapePressed?()
            return true
        }
        return false
    }

    private func handleDirectTypeEntry(event: NSEvent, flags: NSEvent.ModifierFlags) -> Bool {
        guard let onPrintableCharTyped else { return false }
        let disallowed: NSEvent.ModifierFlags = [.command, .control, .option]
        guard flags.isDisjoint(with: disallowed),
              let chars = event.characters,
              !chars.isEmpty,
              let scalar = chars.unicodeScalars.first,
              !CharacterSet.controlCharacters.contains(scalar),
              scalar.value < 0xF700
        else { return false }
        onPrintableCharTyped(chars)
        return true
    }

    override func mouseDown(with event: NSEvent) {
        let localPoint = convert(event.locationInWindow, from: nil)
        let row = row(at: localPoint)
        let col = column(at: localPoint)
        super.mouseDown(with: event)
        if row >= 0, col >= 0 {
            onCellClicked?(row, col)
            if let onCellClickedAtPoint {
                let cellPoint: NSPoint = if let cellView = view(atColumn: col, row: row, makeIfNecessary: false) {
                    cellView.convert(event.locationInWindow, from: nil)
                } else {
                    .zero
                }
                onCellClickedAtPoint(row, col, cellPoint)
            }
            if event.clickCount == 2 {
                onCellDoubleClicked?(row, col)
            }
        }
    }
}

/// Soft-tinted `NSTableRowView` shared across Data / Structure / Index grids.
/// Keeps `interiorBackgroundStyle == .normal` so text never inverts to white, preserving
/// draft-badge semantics, muted `NULL` sentinels, and crisp focused-cell border contrast.
@MainActor
final class TableRayGridRowView: NSTableRowView {
    override var interiorBackgroundStyle: NSView.BackgroundStyle {
        .normal
    }

    override var isEmphasized: Bool {
        didSet {
            guard oldValue != isEmphasized else { return }
            syncCellsSelectionEmphasis()
            needsDisplay = true
        }
    }

    override var isSelected: Bool {
        didSet {
            guard oldValue != isSelected else { return }
            syncCellsSelectionEmphasis()
            needsDisplay = true
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
    }

    override func drawSelection(in _: NSRect) {
        guard selectionHighlightStyle != .none else { return }
        let fillColor = isEmphasized
            ? SemanticTokens.gridSelectedRowActiveNSColor
            : SemanticTokens.gridSelectedRowInactiveNSColor
        fillColor.setFill()
        bounds.fill()
    }

    private func syncCellsSelectionEmphasis() {
        for idx in 0 ..< numberOfColumns {
            if let cell = view(atColumn: idx) as? TableRayGridCellView {
                cell.setRowSelectionEmphasis(isSelected: isSelected, isEmphasized: isEmphasized)
            }
        }
    }
}

/// Lightweight frame-laid-out cell view avoiding AutoLayout churn for `ADR-0009` 200-column scrolling,
/// with on-demand inline `NSTextField` editing support.
@MainActor
final class TableRayGridCellView: NSTableCellView {
    let label = NSTextField(labelWithString: "")
    let topDividerLayer = CALayer()
    let leftAccentLayer = CALayer()
    var pickerChevronView: NSImageView?
    private var checkboxButton: NSButton?
    private var onCheckboxToggle: ((Bool) -> Void)?
    var activeComboBox: NSComboBox?
    var isInlineEditing = false
    var isComboBoxEditing = false
    var currentDraftBadge: DraftCellBadgeKind?
    var currentShowLeftAccent = false
    var isTopInsertSeparatorVisible = false
    var isCellFocused = false
    var isRowNumberGutter = false
    var isRowSelected = false
    var isRowEmphasized = true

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
        label.focusRingType = .none
        addSubview(label)
        textField = label

        topDividerLayer.isHidden = true
        leftAccentLayer.isHidden = true
        layer?.addSublayer(topDividerLayer)
        layer?.addSublayer(leftAccentLayer)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        nil
    }

    override func viewDidMoveToSuperview() {
        super.viewDidMoveToSuperview()
        if let rowView = superview as? TableRayGridRowView {
            setRowSelectionEmphasis(isSelected: rowView.isSelected, isEmphasized: rowView.isEmphasized)
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        refreshHighlightAppearance()
    }

    override func layout() {
        super.layout()
        if let checkbox = checkboxButton, !checkbox.isHidden {
            let size: CGFloat = 14
            checkbox.frame = NSRect(
                x: floor((bounds.width - size) / 2),
                y: floor((bounds.height - size) / 2),
                width: size,
                height: size
            )
        } else if let comboBox = activeComboBox {
            comboBox.frame = NSRect(
                x: 2,
                y: 1,
                width: max(0, bounds.width - 4),
                height: max(0, bounds.height - 2)
            )
        } else if isInlineEditing {
            label.frame = NSRect(x: 4, y: 2, width: max(0, bounds.width - 8), height: max(0, bounds.height - 4))
        } else {
            layoutStaticLabelAndChevron()
        }
        topDividerLayer.frame = NSRect(x: 0, y: bounds.height - 1, width: bounds.width, height: 1)
        leftAccentLayer.frame = NSRect(x: 0, y: 0, width: 2.5, height: bounds.height)
    }

    private func layoutStaticLabelAndChevron() {
        let showChevron = pickerChevronView?.isHidden == false
        let textHeight = ceil(label.intrinsicContentSize.height)
        let yPos = max(0, floor((bounds.height - textHeight) / 2))
        if label.alignment == .center, showChevron {
            let symInset: CGFloat = 20
            label.frame = NSRect(
                x: symInset,
                y: yPos,
                width: max(0, bounds.width - symInset * 2),
                height: textHeight
            )
        } else {
            let rightInset: CGFloat = showChevron ? 24 : 8
            label.frame = NSRect(
                x: 8,
                y: yPos,
                width: max(0, bounds.width - 8 - rightInset),
                height: textHeight
            )
        }
        if let chevron = pickerChevronView, !chevron.isHidden {
            let chevronSize: CGFloat = 12
            let chevronY = max(0, floor((bounds.height - chevronSize) / 2))
            chevron.frame = NSRect(
                x: max(0, bounds.width - 18),
                y: chevronY,
                width: chevronSize,
                height: chevronSize
            )
        }
    }

    func isPickerChevronHit(at pointInCell: NSPoint) -> Bool {
        guard let chevron = pickerChevronView, !chevron.isHidden else { return false }
        return pointInCell.x >= bounds.width - 22
    }

    func setCheckbox(checked: Bool, enabled: Bool, onToggle: @escaping (Bool) -> Void) {
        let button: NSButton
        if let existing = checkboxButton {
            button = existing
        } else {
            let created = NSButton(checkboxWithTitle: "", target: self, action: #selector(handleCheckboxClick(_:)))
            created.controlSize = .small
            created.focusRingType = .none
            addSubview(created)
            checkboxButton = created
            button = created
        }
        onCheckboxToggle = onToggle
        button.state = checked ? .on : .off
        button.isEnabled = enabled
        button.isHidden = false
        label.isHidden = true
        pickerChevronView?.isHidden = true
        needsLayout = true
    }

    func clearCheckbox() {
        onCheckboxToggle = nil
        if let checkbox = checkboxButton, !checkbox.isHidden {
            checkbox.isHidden = true
            label.isHidden = isComboBoxEditing
            needsLayout = true
        }
    }

    @objc private func handleCheckboxClick(_ sender: NSButton) {
        onCheckboxToggle?(sender.state == .on)
    }

    func setPickerChevronVisible(_ visible: Bool) {
        if visible {
            if pickerChevronView == nil {
                let imageView = NSImageView()
                let symbol = NSImage(
                    systemSymbolName: "chevron.up.chevron.down",
                    accessibilityDescription: nil
                )?.withSymbolConfiguration(.init(pointSize: 9.5, weight: .regular))
                imageView.image = symbol
                imageView.contentTintColor = .tertiaryLabelColor
                imageView.imageScaling = .scaleProportionallyDown
                addSubview(imageView)
                pickerChevronView = imageView
            }
            pickerChevronView?.isHidden = isInlineEditing || isComboBoxEditing
            needsLayout = true
        } else if let chevron = pickerChevronView, !chevron.isHidden {
            chevron.isHidden = true
            needsLayout = true
        }
    }
}
