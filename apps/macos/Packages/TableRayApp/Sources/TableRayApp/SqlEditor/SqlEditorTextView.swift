import AppKit

/// TextKit 2 `NSTextView` subclass for SQL editing with IME composition safety and zero-undo-pollution highlighting.
@MainActor
public final class SqlTextKit2TextView: NSTextView {
    public var onRunShortcut: (() -> Void)?
    public var onRunScriptShortcut: (() -> Void)?
    public var onCancelShortcut: (() -> Void)?
    public var onEscapeShortcut: (() -> Void)?
    public var onSelectionOrCursorChanged: ((NSRange) -> Void)?
    public var completionDialect: AppEngineKind = .mysql
    public var completionMetadataProvider: (() -> SqlCompletionMetadata)?

    static let shortcutModifierMask: NSEvent.ModifierFlags = [.command, .control, .option, .shift]

    let completionPanel = SqlCompletionPanelController()
    var completionDebounceTask: Task<Void, Never>?
    var isApplyingCompletion = false
    private var lastHighlightResult: SqlHighlightResult?
    private var lastHighlightFontSize: CGFloat = 13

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
        textView.completionPanel.onSelectItem = { [weak textView] item in
            textView?.applyCompletion(item)
        }
        textView.completionPanel.onExternalDismiss = { [weak textView] in
            textView?.dismissCompletion()
        }
        return textView
    }

    public var isUsingTextKit2: Bool {
        textLayoutManager != nil && textContentStorage != nil
    }

    override public func keyDown(with event: NSEvent) {
        // Never intercept keys while Chinese/Japanese IME is composing candidate text (DESIGN.md §6.2).
        if hasMarkedText() {
            dismissCompletion()
            super.keyDown(with: event)
            return
        }

        let flags = event.modifierFlags.intersection(Self.shortcutModifierMask)
        if flags == .control, event.keyCode == 49 {
            scheduleCompletion(immediate: true)
            return
        }
        if handleCompletionKeyDown(event, flags: flags) {
            return
        }
        if handleCommandShortcut(event, flags: flags) {
            return
        }
        super.keyDown(with: event)
    }

    private func handleCommandShortcut(_ event: NSEvent, flags: NSEvent.ModifierFlags) -> Bool {
        let isReturn = event.keyCode == 36 || event.keyCode == 76
        if flags == [.command, .shift], isReturn {
            dismissCompletion()
            onRunScriptShortcut?()
            return true
        }
        if flags == .command, isReturn {
            dismissCompletion()
            onRunShortcut?()
            return true
        }
        if flags == .command, event.charactersIgnoringModifiers == "." {
            dismissCompletion()
            onCancelShortcut?()
            return true
        }
        if event.keyCode == 53, flags.isEmpty {
            onEscapeShortcut?()
            return true
        }
        return false
    }

    override public func cancelOperation(_: Any?) {
        if completionPanel.isVisible || completionDebounceTask != nil {
            dismissCompletion()
            return
        }
        onEscapeShortcut?()
    }

    override public func mouseDown(with event: NSEvent) {
        dismissCompletion()
        super.mouseDown(with: event)
    }

    override public func viewWillMove(toWindow newWindow: NSWindow?) {
        if newWindow !== window {
            dismissCompletion()
        }
        super.viewWillMove(toWindow: newWindow)
    }

    override public func resignFirstResponder() -> Bool {
        dismissCompletion()
        return super.resignFirstResponder()
    }

    override public func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        backgroundColor = .textBackgroundColor
        textColor = SemanticTokens.sqlPlainNSColor
        insertionPointColor = .controlAccentColor
        let paragraph = defaultParagraphStyle ?? {
            let style = NSMutableParagraphStyle()
            style.lineHeightMultiple = 1.45
            return style
        }()
        typingAttributes = [
            .font: font ?? SemanticTokens.sqlEditorNSFont(size: lastHighlightFontSize),
            .foregroundColor: SemanticTokens.sqlPlainNSColor,
            .paragraphStyle: paragraph,
        ]
        if let lastHighlightResult {
            applyHighlightResult(lastHighlightResult, fontSize: lastHighlightFontSize)
        }
        needsDisplay = true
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
        lastHighlightResult = result
        lastHighlightFontSize = fontSize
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
            var attrs: [NSAttributedString.Key: Any] = [
                .foregroundColor: SemanticTokens.sqlSyntaxNSColor(for: span.kind),
                .font: baseFont,
            ]
            if span.kind == .unterminated {
                attrs[.backgroundColor] = SemanticTokens.sqlErrorBackgroundNSColor
            }
            layoutManager.setRenderingAttributes(attrs, for: textRange)
        }
    }
}
