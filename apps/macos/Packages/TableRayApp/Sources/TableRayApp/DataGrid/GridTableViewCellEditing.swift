import AppKit

/// Inline `NSTextField` / `NSComboBox` editing and draft-badge helpers for `TableRayGridCellView`.
extension TableRayGridCellView {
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
