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
        isTopInsertSeparatorVisible = visible
        refreshHighlightAppearance()
    }

    func setFocusedCellHighlight(_ focused: Bool, isEmphasized: Bool? = nil) {
        isCellFocused = focused
        if let isEmphasized {
            isRowEmphasized = isEmphasized
        }
        refreshHighlightAppearance()
    }

    func setRowNumberGutter(_ isRowNumber: Bool, isSelected: Bool, isEmphasized: Bool) {
        isRowNumberGutter = isRowNumber
        isRowSelected = isSelected
        isRowEmphasized = isEmphasized
        refreshHighlightAppearance()
    }

    func setRowSelectionEmphasis(isSelected: Bool, isEmphasized: Bool) {
        isRowSelected = isSelected
        isRowEmphasized = isEmphasized
        refreshHighlightAppearance()
    }

    func applyDraftBadge(_ badge: DraftCellBadgeKind?, showLeftAccent: Bool = false) {
        currentDraftBadge = badge
        currentShowLeftAccent = showLeftAccent
        refreshHighlightAppearance()
    }

    func refreshHighlightAppearance() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            applyTopInsertSeparator()
            applyBackgroundAndLeftAccent()
            applyFocusBorder()
            applyRowNumberHighlightIfNeeded()
        }
    }

    private func applyTopInsertSeparator() {
        topDividerLayer.isHidden = !isTopInsertSeparatorVisible
        if isTopInsertSeparatorVisible {
            topDividerLayer.backgroundColor = SemanticTokens.gridInsertDividerNSColor.cgColor
        }
    }

    private func applyBackgroundAndLeftAccent() {
        leftAccentLayer.isHidden = true
        switch currentDraftBadge {
        case .none:
            if isCellFocused {
                let fill = isRowEmphasized
                    ? SemanticTokens.gridSelectedCellActiveNSColor
                    : SemanticTokens.gridSelectedCellInactiveNSColor
                layer?.backgroundColor = fill.cgColor
            } else {
                layer?.backgroundColor = nil
            }
        case .added:
            layer?.backgroundColor = SemanticTokens.gridDraftAddedNSColor.cgColor
        case .addedEdited:
            layer?.backgroundColor = SemanticTokens.gridDraftAddedEditedNSColor.cgColor
        case .requiredMissing:
            layer?.backgroundColor = SemanticTokens.gridDraftMissingNSColor.cgColor
        case .modified:
            layer?.backgroundColor = SemanticTokens.gridDraftModifiedNSColor.cgColor
            if currentShowLeftAccent {
                leftAccentLayer.backgroundColor = SemanticTokens.gridDraftModifiedAccentNSColor.cgColor
                leftAccentLayer.isHidden = false
            }
        case .deleted:
            layer?.backgroundColor = SemanticTokens.gridDraftDeletedNSColor.cgColor
        case .conflict:
            layer?.backgroundColor = SemanticTokens.gridDraftConflictNSColor.cgColor
            if currentShowLeftAccent {
                leftAccentLayer.backgroundColor = SemanticTokens.gridDraftConflictAccentNSColor.cgColor
                leftAccentLayer.isHidden = false
            }
        }
    }

    private func applyFocusBorder() {
        if isCellFocused {
            layer?.borderWidth = isRowEmphasized ? 1.5 : 1.0
            let borderColor = isRowEmphasized
                ? SemanticTokens.gridSelectedCellBorderNSColor
                : SemanticTokens.gridSelectedCellInactiveBorderNSColor
            layer?.borderColor = borderColor.cgColor
            layer?.cornerRadius = 2
        } else {
            layer?.borderWidth = 0
            layer?.borderColor = nil
            layer?.cornerRadius = 0
        }
    }

    private func applyRowNumberHighlightIfNeeded() {
        guard isRowNumberGutter else { return }
        label.font = isRowSelected
            ? SemanticTokens.gridRowNumberSelectedNSFont
            : SemanticTokens.gridRowNumberNSFont
        guard currentDraftBadge == nil else { return }
        if isRowSelected {
            label.textColor = isRowEmphasized ? .controlAccentColor : .secondaryLabelColor
        } else {
            label.textColor = .tertiaryLabelColor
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
