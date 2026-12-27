import AppKit
import SwiftUI

/// TextKit 2 `NSTextView` subclass for SQL editing with IME composition safety and zero-undo-pollution highlighting.
@MainActor
public final class SqlTextKit2TextView: NSTextView {
    public var onRunShortcut: (() -> Void)?
    public var onCancelShortcut: (() -> Void)?
    public var onEscapeShortcut: (() -> Void)?
    public var onSelectionOrCursorChanged: ((NSRange) -> Void)?

    public static func makeTextKit2Editor(frame: NSRect) -> SqlTextKit2TextView {
        let textView = SqlTextKit2TextView(usingTextLayoutManager: true)
        textView.frame = frame
        textView.minSize = NSSize(width: 0, height: frame.height)
        textView.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = [.width]
        textView.allowsUndo = true
        textView.isRichText = false
        textView.importsGraphics = false
        textView.isAutomaticQuoteSubstitutionEnabled = false
        textView.isAutomaticDashSubstitutionEnabled = false
        textView.isAutomaticTextReplacementEnabled = false
        textView.isAutomaticSpellingCorrectionEnabled = false
        textView.isContinuousSpellCheckingEnabled = false
        textView.isGrammarCheckingEnabled = false
        textView.font = SemanticTokens.sqlEditorNSFont()
        textView.textColor = SemanticTokens.sqlPlainNSColor
        textView.backgroundColor = .textBackgroundColor
        textView.insertionPointColor = .controlAccentColor
        textView.textContainerInset = NSSize(width: 10, height: 10)
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineHeightMultiple = 1.45
        textView.defaultParagraphStyle = paragraph
        textView.typingAttributes = [
            .font: SemanticTokens.sqlEditorNSFont(),
            .foregroundColor: SemanticTokens.sqlPlainNSColor,
            .paragraphStyle: paragraph,
        ]
        return textView
    }

    public var isUsingTextKit2: Bool {
        textLayoutManager != nil && textContentStorage != nil
    }

    override public func keyDown(with event: NSEvent) {
        // Never intercept keys while Chinese/Japanese IME is composing candidate text (DESIGN.md §6.2).
        if hasMarkedText() {
            super.keyDown(with: event)
            return
        }

        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        // Cmd+Return runs selection or current statement
        if flags == .command, event.keyCode == 36 || event.keyCode == 76 {
            onRunShortcut?()
            return
        }
        // Cmd+. cancels active run
        if flags == .command, event.charactersIgnoringModifiers == "." {
            onCancelShortcut?()
            return
        }
        // Esc dismisses top layer when not composing IME
        if event.keyCode == 53, flags.isEmpty {
            onEscapeShortcut?()
            return
        }

        super.keyDown(with: event)
    }

    override public func setSelectedRange(
        _ charRange: NSRange,
        affinity: NSSelectionAffinity,
        stillSelecting stillSelectingFlag: Bool
    ) {
        super.setSelectedRange(charRange, affinity: affinity, stillSelecting: stillSelectingFlag)
        if !stillSelectingFlag {
            onSelectionOrCursorChanged?(charRange)
        }
    }

    /// Applies syntax highlight colors exclusively via TextKit 2 rendering attributes so `NSTextStorage`
    /// and `UndoManager` are NEVER mutated and active IME `markedRange()` is strictly preserved.
    public func applyHighlightResult(_ result: SqlHighlightResult, fontSize: CGFloat = 13) {
        guard let layoutManager = textLayoutManager,
              let contentStorage = textContentStorage
        else {
            return
        }

        let documentLen = (string as NSString).length
        guard documentLen > 0 else { return }

        let baseRange = contentStorage.documentRange
        let baseFont = SemanticTokens.sqlEditorNSFont(size: fontSize)
        layoutManager.setRenderingAttributes(
            [
                .foregroundColor: SemanticTokens.sqlPlainNSColor,
                .font: baseFont,
            ],
            for: baseRange
        )

        if result.degradedToPlainText {
            return
        }

        let marked = hasMarkedText() ? markedRange() : NSRange(location: NSNotFound, length: 0)
        let docStart = baseRange.location

        for span in result.spans {
            let nsRange = span.nsRange
            guard nsRange.location >= 0, nsRange.location + nsRange.length <= documentLen else {
                continue
            }
            if marked.location != NSNotFound, NSIntersectionRange(nsRange, marked).length > 0 {
                continue
            }
            guard let startLoc = contentStorage.location(docStart, offsetBy: nsRange.location),
                  let endLoc = contentStorage.location(startLoc, offsetBy: nsRange.length),
                  let textRange = NSTextRange(location: startLoc, end: endLoc)
            else {
                continue
            }
            layoutManager.setRenderingAttributes(
                [
                    .foregroundColor: Self.nsColor(for: span.kind),
                    .font: baseFont,
                ],
                for: textRange
            )
        }
    }

    /// Computes approximate UTF-16 range currently visible in the enclosing scroll view.
    public func visibleUTF16Range() -> NSRange? {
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
    public func jumpTo(line: Int, column: Int) {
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

    private static func nsColor(for kind: SqlHighlightKind) -> NSColor {
        switch kind {
        case .keyword: SemanticTokens.sqlKeywordNSColor
        case .string: SemanticTokens.sqlStringNSColor
        case .dollarString: SemanticTokens.sqlDollarStringNSColor
        case .identifier: SemanticTokens.sqlIdentifierNSColor
        case .comment: SemanticTokens.sqlCommentNSColor
        case .number: SemanticTokens.sqlNumberNSColor
        case .unterminated: SemanticTokens.sqlErrorNSColor
        }
    }
}

/// One-shot cursor jump request for clickable SQL error coordinates.
public struct SqlJumpTarget: Sendable, Equatable {
    public let line: Int
    public let column: Int
    public let token: UInt64

    public init(line: Int, column: Int, token: UInt64) {
        self.line = line
        self.column = column
        self.token = token
    }
}

/// SwiftUI bridge hosting `SqlTextKit2TextView` with background highlighting and selection/cursor syncing.
public struct SqlEditorViewRepresentable: NSViewRepresentable {
    @Binding public var text: String
    public let dialect: AppDialect
    public let fontSize: CGFloat
    public let jumpTarget: SqlJumpTarget?
    public let onSelectionChange: (NSRange) -> Void
    public let onRunShortcut: () -> Void
    public let onCancelShortcut: () -> Void
    public let onEscapeShortcut: () -> Void

    public init(
        text: Binding<String>,
        dialect: AppDialect,
        fontSize: CGFloat = 13,
        jumpTarget: SqlJumpTarget? = nil,
        onSelectionChange: @escaping (NSRange) -> Void,
        onRunShortcut: @escaping () -> Void,
        onCancelShortcut: @escaping () -> Void,
        onEscapeShortcut: @escaping () -> Void
    ) {
        _text = text
        self.dialect = dialect
        self.fontSize = fontSize
        self.jumpTarget = jumpTarget
        self.onSelectionChange = onSelectionChange
        self.onRunShortcut = onRunShortcut
        self.onCancelShortcut = onCancelShortcut
        self.onEscapeShortcut = onEscapeShortcut
    }

    public func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    public func makeNSView(context: Context) -> NSView {
        let container = SqlEditorContainerNSView(frame: NSRect(x: 0, y: 0, width: 800, height: 320))
        let textView = container.textView
        textView.delegate = context.coordinator
        textView.string = text
        textView.font = SemanticTokens.sqlEditorNSFont(size: fontSize)
        textView.onRunShortcut = onRunShortcut
        textView.onCancelShortcut = onCancelShortcut
        textView.onEscapeShortcut = onEscapeShortcut
        textView.onSelectionOrCursorChanged = { [weak container] range in
            container?.gutterView.needsDisplay = true
            onSelectionChange(range)
        }

        context.coordinator.containerView = container
        context.coordinator.textView = textView
        context.coordinator.observeScrollBounds(of: container.scrollView)
        container.updateGutterMetrics(fontSize: fontSize)
        context.coordinator.scheduleHighlight(immediate: true)
        return container
    }

    public func updateNSView(_ nsView: NSView, context: Context) {
        context.coordinator.parent = self
        guard let container = nsView as? SqlEditorContainerNSView else { return }
        let textView = container.textView
        textView.onRunShortcut = onRunShortcut
        textView.onCancelShortcut = onCancelShortcut
        textView.onEscapeShortcut = onEscapeShortcut
        textView.onSelectionOrCursorChanged = { [weak container] range in
            container?.gutterView.needsDisplay = true
            onSelectionChange(range)
        }

        if textView.string != text, !textView.hasMarkedText() {
            let prevSel = textView.selectedRange()
            textView.string = text
            let maxLen = (text as NSString).length
            let clampedLoc = min(prevSel.location, maxLen)
            let clampedLen = min(prevSel.length, maxLen - clampedLoc)
            textView.setSelectedRange(NSRange(location: clampedLoc, length: clampedLen))
            container.updateGutterMetrics(fontSize: fontSize)
            context.coordinator.scheduleHighlight(immediate: true)
        } else if context.coordinator.lastDialect != dialect || context.coordinator.lastFontSize != fontSize {
            context.coordinator.lastDialect = dialect
            context.coordinator.lastFontSize = fontSize
            textView.font = SemanticTokens.sqlEditorNSFont(size: fontSize)
            container.updateGutterMetrics(fontSize: fontSize)
            context.coordinator.scheduleHighlight(immediate: true)
        }

        if let target = jumpTarget, target.token != context.coordinator.lastJumpToken {
            context.coordinator.lastJumpToken = target.token
            textView.jumpTo(line: target.line, column: target.column)
            container.gutterView.needsDisplay = true
        }
    }

    @MainActor
    public final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: SqlEditorViewRepresentable
        weak var containerView: SqlEditorContainerNSView?
        weak var textView: SqlTextKit2TextView?
        var lastDialect: AppDialect
        var lastFontSize: CGFloat
        var lastJumpToken: UInt64 = 0

        private let highlighter = BackgroundSqlHighlighter()
        private var revision: UInt64 = 0
        private var highlightTask: Task<Void, Never>?

        init(parent: SqlEditorViewRepresentable) {
            self.parent = parent
            lastDialect = parent.dialect
            lastFontSize = parent.fontSize
        }

        func observeScrollBounds(of scrollView: NSScrollView) {
            NotificationCenter.default.addObserver(
                self,
                selector: #selector(handleScrollBoundsDidChange(_:)),
                name: NSView.boundsDidChangeNotification,
                object: scrollView.contentView
            )
        }

        @objc private func handleScrollBoundsDidChange(_: Notification) {
            containerView?.gutterView.needsDisplay = true
        }

        public func textDidChange(_ notification: Notification) {
            guard let textView = notification.object as? SqlTextKit2TextView else { return }
            if !textView.hasMarkedText() {
                parent.text = textView.string
            }
            containerView?.updateGutterMetrics(fontSize: parent.fontSize)
            scheduleHighlight(immediate: false)
        }

        public func scheduleHighlight(immediate: Bool) {
            guard let textView else { return }
            revision &+= 1
            let currentRev = revision
            let snapshot = textView.string
            let dialect = parent.dialect
            let fontSize = parent.fontSize
            let visibleRange = textView.visibleUTF16Range()

            highlightTask?.cancel()
            highlightTask = Task { [weak self, highlighter] in
                if !immediate {
                    try? await Task.sleep(for: .milliseconds(55))
                }
                guard !Task.isCancelled else { return }
                let result = await highlighter.highlight(
                    text: snapshot,
                    dialect: dialect,
                    revision: currentRev,
                    viewportUTF16Range: visibleRange
                )
                guard !Task.isCancelled else { return }
                await MainActor.run {
                    guard let self, self.revision == result.revision, let view = self.textView else {
                        return
                    }
                    view.applyHighlightResult(result, fontSize: fontSize)
                }
            }
        }
    }
}
