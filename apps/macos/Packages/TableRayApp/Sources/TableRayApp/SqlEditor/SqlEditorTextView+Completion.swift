import AppKit
import Foundation

/// IME-safe local metadata completion popup coordination for `SqlTextKit2TextView` (`M4-09`).
public extension SqlTextKit2TextView {
    func dismissCompletion() {
        completionDebounceTask?.cancel()
        completionDebounceTask = nil
        completionPanel.dismiss()
    }

    func scheduleCompletion(immediate: Bool) {
        completionDebounceTask?.cancel()
        completionDebounceTask = nil
        if hasMarkedText() {
            completionPanel.dismiss()
            return
        }
        if !immediate, !shouldAutoTriggerCompletion(at: selectedRange().location) {
            completionPanel.dismiss()
            return
        }
        completionDebounceTask = Task { [weak self] in
            if !immediate {
                try? await Task.sleep(for: .milliseconds(120))
            }
            guard !Task.isCancelled else { return }
            await MainActor.run {
                self?.presentCompletionIfNeeded(allowShortPrefix: immediate)
            }
        }
    }

    internal func handleCompletionKeyDown(_ event: NSEvent, flags: NSEvent.ModifierFlags) -> Bool {
        guard completionPanel.isVisible else { return false }
        if flags.contains(.command) || flags.contains(.control) {
            dismissCompletion()
            return false
        }
        switch event.keyCode {
        case 125 where flags.isEmpty:
            completionPanel.moveSelection(delta: 1)
            return true
        case 126 where flags.isEmpty:
            completionPanel.moveSelection(delta: -1)
            return true
        case 48 where flags.isEmpty, 36 where flags.isEmpty, 76 where flags.isEmpty:
            if let item = completionPanel.selectedItem {
                applyCompletion(item)
                return true
            }
            dismissCompletion()
            return false
        case 53 where flags.isEmpty:
            dismissCompletion()
            return true
        case 123, 124, 125, 126, 115, 119, 116, 121:
            dismissCompletion()
            return false
        default:
            return false
        }
    }

    internal func applyCompletion(_ item: SqlCompletionItem) {
        guard !hasMarkedText() else {
            dismissCompletion()
            return
        }
        let nsText = string as NSString
        let cursor = max(0, min(selectedRange().location, nsText.length))
        var tokenStart = cursor
        while tokenStart > 0 {
            let unit = nsText.character(at: tokenStart - 1)
            guard let scalar = UnicodeScalar(unit) else { break }
            let char = Character(scalar)
            if char.isLetter || char.isNumber || char == "_" {
                tokenStart -= 1
            } else {
                break
            }
        }
        let replaceRange = NSRange(location: tokenStart, length: cursor - tokenStart)
        if shouldChangeText(in: replaceRange, replacementString: item.label) {
            isApplyingCompletion = true
            defer { isApplyingCompletion = false }
            replaceCharacters(in: replaceRange, with: item.label)
            didChangeText()
            let newCursor = NSRange(location: tokenStart + (item.label as NSString).length, length: 0)
            setSelectedRange(newCursor)
        }
        dismissCompletion()
    }

    private func presentCompletionIfNeeded(allowShortPrefix: Bool) {
        guard !hasMarkedText(),
              let window,
              window.firstResponder === self,
              !NSApp.isActive || window.isKeyWindow
        else {
            dismissCompletion()
            return
        }
        let cursor = selectedRange().location
        if !allowShortPrefix, !shouldAutoTriggerCompletion(at: cursor) {
            dismissCompletion()
            return
        }
        let meta = completionMetadataProvider?() ?? SqlCompletionMetadata(schemas: [], tables: [], columnsByTable: [:])
        let items = SqlCompletionEngine.suggest(
            in: string,
            cursorUTF16: cursor,
            dialect: completionDialect,
            hasMarkedText: hasMarkedText(),
            schemas: meta.schemas,
            tables: meta.tables,
            columnsByTable: meta.columnsByTable,
            limit: 16
        )
        guard !items.isEmpty else {
            dismissCompletion()
            return
        }
        let caretRect = firstRect(forCharacterRange: NSRange(location: cursor, length: 0), actualRange: nil)
        completionPanel.show(items: items, anchoredTo: caretRect, parentWindow: window)
    }

    private func shouldAutoTriggerCompletion(at cursorUTF16: Int) -> Bool {
        let nsText = string as NSString
        let clamped = max(0, min(cursorUTF16, nsText.length))
        guard clamped > 0 else { return false }
        let prefix = nsText.substring(to: clamped)
        if prefix.hasSuffix(".") {
            return true
        }
        var count = 0
        for char in prefix.reversed() {
            if char.isLetter || char.isNumber || char == "_" {
                count += 1
            } else {
                break
            }
        }
        return count >= 2
    }

    /// Computes approximate UTF-16 range currently visible in the enclosing scroll view.
    func visibleUTF16Range() -> NSRange? {
        let len = (string as NSString).length
        guard len > 0 else { return nil }
        guard let layoutManager = textLayoutManager,
              let contentStorage = textContentStorage
        else {
            return NSRange(location: 0, length: len)
        }
        let visible = visibleRect
        guard let startFragment = layoutManager.textLayoutFragment(for: CGPoint(x: 0, y: max(0, visible.minY))),
              let endFragment = layoutManager.textLayoutFragment(for: CGPoint(x: 0, y: max(0, visible.maxY)))
        else {
            return NSRange(location: 0, length: len)
        }
        let docStart = contentStorage.documentRange.location
        let startOffset = contentStorage.offset(from: docStart, to: startFragment.rangeInElement.location)
        let endOffset = contentStorage.offset(from: docStart, to: endFragment.rangeInElement.endLocation)
        let clampedStart = max(0, min(len, startOffset))
        let clampedEnd = max(clampedStart, min(len, endOffset))
        return NSRange(location: clampedStart, length: clampedEnd - clampedStart)
    }

    /// Moves cursor to 1-based `(line, column)` and scrolls it into view (used for clickable SQL error jump).
    func jumpTo(line: Int, column: Int) {
        let targetLine = max(1, line)
        let targetCol = max(1, column)
        let nsText = string as NSString
        var currentLine = 1
        var offset = 0
        while currentLine < targetLine, offset < nsText.length {
            let lineRange = nsText.lineRange(for: NSRange(location: offset, length: 0))
            offset = NSMaxRange(lineRange)
            currentLine += 1
        }
        let clamped = min(nsText.length, offset + targetCol - 1)
        let range = NSRange(location: clamped, length: 0)
        setSelectedRange(range)
        scrollRangeToVisible(range)
        window?.makeFirstResponder(self)
    }
}
