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
    var onCellDoubleClicked: ((Int, Int) -> Void)?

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
            if event.clickCount == 2 {
                onCellDoubleClicked?(row, col)
            }
        }
    }
}

/// Lightweight frame-laid-out cell view avoiding AutoLayout churn for `ADR-0009` 200-column scrolling,
/// with on-demand inline `NSTextField` editing support.
@MainActor
final class TableRayGridCellView: NSTableCellView {
    let label = NSTextField(labelWithString: "")
    private let topDividerLayer = CALayer()
    private let leftAccentLayer = CALayer()
    private var pickerChevronView: NSImageView?
    private var activeComboBox: NSComboBox?
    private(set) var isInlineEditing = false
    private(set) var isComboBoxEditing = false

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

    override func layout() {
        super.layout()
        if let comboBox = activeComboBox {
            comboBox.frame = NSRect(
                x: 2,
                y: 1,
                width: max(0, bounds.width - 4),
                height: max(0, bounds.height - 2)
            )
        } else if isInlineEditing {
            label.frame = NSRect(x: 4, y: 2, width: max(0, bounds.width - 8), height: max(0, bounds.height - 4))
        } else {
            let showChevron = pickerChevronView?.isHidden == false
            let rightInset: CGFloat = showChevron ? 24 : 8
            let textHeight = ceil(label.intrinsicContentSize.height)
            let yPos = max(0, floor((bounds.height - textHeight) / 2))
            label.frame = NSRect(
                x: 8,
                y: yPos,
                width: max(0, bounds.width - 8 - rightInset),
                height: textHeight
            )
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
        topDividerLayer.frame = NSRect(x: 0, y: bounds.height - 1, width: bounds.width, height: 1)
        leftAccentLayer.frame = NSRect(x: 0, y: 0, width: 2.5, height: bounds.height)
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

    func setDisplayText(
        _ text: String,
        font: NSFont,
        color: NSColor,
        alignment: NSTextAlignment,
        strikethrough: Bool = false
    ) {
        label.font = font
        label.textColor = color
        label.alignment = alignment
        if strikethrough {
            label.attributedStringValue = NSAttributedString(
                string: text,
                attributes: [
                    .font: font,
                    .foregroundColor: color,
                    .strikethroughStyle: NSUnderlineStyle.single.rawValue,
                    .strikethroughColor: color.withAlphaComponent(0.65),
                ]
            )
        } else {
            label.stringValue = text
        }
    }

    func setTopInsertSeparatorVisible(_ visible: Bool) {
        topDividerLayer.isHidden = !visible
        if visible {
            topDividerLayer.backgroundColor = NSColor.systemGreen.withAlphaComponent(0.40).cgColor
        }
    }

    func setFocusedCellHighlight(_ focused: Bool) {
        layer?.borderWidth = focused ? 1.5 : 0
        layer?.borderColor = focused ? SemanticTokens.gridSelectedCellBorderNSColor.cgColor : nil
        layer?.cornerRadius = focused ? 2 : 0
    }

    func applyDraftBadge(_ badge: DraftCellBadgeKind?, showLeftAccent: Bool = false) {
        leftAccentLayer.isHidden = true
        switch badge {
        case .none:
            layer?.backgroundColor = nil
        case .added:
            layer?.backgroundColor = NSColor.systemGreen.withAlphaComponent(0.08).cgColor
        case .addedEdited:
            layer?.backgroundColor = NSColor.systemGreen.withAlphaComponent(0.16).cgColor
        case .requiredMissing:
            layer?.backgroundColor = NSColor.systemOrange.withAlphaComponent(0.18).cgColor
        case .modified:
            layer?.backgroundColor = NSColor.systemBlue.withAlphaComponent(0.14).cgColor
            if showLeftAccent {
                leftAccentLayer.backgroundColor = NSColor.systemBlue.withAlphaComponent(0.70).cgColor
                leftAccentLayer.isHidden = false
            }
        case .deleted:
            layer?.backgroundColor = NSColor.systemRed.withAlphaComponent(0.14).cgColor
        case .conflict:
            layer?.backgroundColor = NSColor.systemOrange.withAlphaComponent(0.22).cgColor
            if showLeftAccent {
                leftAccentLayer.backgroundColor = NSColor.systemOrange.withAlphaComponent(0.85).cgColor
                leftAccentLayer.isHidden = false
            }
        }
    }

    func beginInlineEdit(
        initialText: String,
        placeholder: String,
        font: NSFont,
        delegate: NSTextFieldDelegate
    ) {
        isInlineEditing = true
        label.delegate = delegate
        label.font = font
        label.textColor = .labelColor
        label.alignment = .left
        label.placeholderString = placeholder
        label.stringValue = initialText
        label.drawsBackground = true
        label.backgroundColor = .textBackgroundColor
        label.isBezeled = true
        label.bezelStyle = .squareBezel
        label.isEditable = true
        label.isSelectable = true
        needsLayout = true
        layoutSubtreeIfNeeded()
        setFocusedCellHighlight(true)
    }

    func endInlineEdit() {
        guard isInlineEditing else { return }
        isInlineEditing = false
        label.delegate = nil
        label.isEditable = false
        label.isSelectable = false
        label.isBezeled = false
        label.drawsBackground = false
        label.placeholderString = nil
        needsLayout = true
    }

    @discardableResult
    func beginComboBoxEdit(
        initialText: String,
        presets: [String],
        placeholder: String,
        font: NSFont,
        delegate: NSComboBoxDelegate
    ) -> NSComboBox {
        endComboBoxEdit()
        isComboBoxEditing = true
        label.isHidden = true
        pickerChevronView?.isHidden = true
        let comboBox = NSComboBox()
        comboBox.isEditable = true
        comboBox.isBordered = true
        comboBox.isBezeled = true
        comboBox.bezelStyle = .squareBezel
        comboBox.controlSize = .small
        comboBox.font = font
        comboBox.placeholderString = placeholder
        comboBox.usesDataSource = false
        comboBox.completes = true
        comboBox.numberOfVisibleItems = 9
        comboBox.hasVerticalScroller = true
        comboBox.addItems(withObjectValues: presets)
        comboBox.stringValue = initialText
        comboBox.delegate = delegate
        addSubview(comboBox)
        activeComboBox = comboBox
        needsLayout = true
        layoutSubtreeIfNeeded()
        setFocusedCellHighlight(true)
        return comboBox
    }

    func endComboBoxEdit() {
        guard isComboBoxEditing || activeComboBox != nil else { return }
        isComboBoxEditing = false
        activeComboBox?.delegate = nil
        activeComboBox?.removeFromSuperview()
        activeComboBox = nil
        label.isHidden = false
        needsLayout = true
    }
}
