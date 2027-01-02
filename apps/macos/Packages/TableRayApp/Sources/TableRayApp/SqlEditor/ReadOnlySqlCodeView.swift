import AppKit
import SwiftUI

/// Read-only SQL code canvas backed by TextKit 2 (`SqlEditorContainerNSView`), providing
/// top-left alignment, full-height line-number gutter, dual-dialect syntax highlighting,
/// native FindBar (`⌘F`), and optional word wrap.
public struct ReadOnlySqlCodeView: NSViewRepresentable {
    public let text: String
    public let dialect: AppEngineKind
    public let fontSize: CGFloat
    public let wordWrap: Bool
    public let onEscape: (() -> Void)?

    public init(
        text: String,
        dialect: AppEngineKind,
        fontSize: CGFloat = 13,
        wordWrap: Bool = false,
        onEscape: (() -> Void)? = nil
    ) {
        self.text = text
        self.dialect = dialect
        self.fontSize = fontSize
        self.wordWrap = wordWrap
        self.onEscape = onEscape
    }

    public func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    public func makeNSView(context: Context) -> NSView {
        let container = SqlEditorContainerNSView(frame: NSRect(x: 0, y: 0, width: 640, height: 320))
        let textView = container.textView
        textView.isEditable = false
        textView.isSelectable = true
        textView.allowsUndo = false
        textView.usesFindBar = true
        textView.isIncrementalSearchingEnabled = true
        textView.textContainerInset = NSSize(width: 10, height: 8)
        textView.font = SemanticTokens.sqlEditorNSFont(size: fontSize)
        textView.string = text
        textView.onEscapeShortcut = onEscape
        textView.onSelectionOrCursorChanged = { [weak container] _ in
            container?.gutterView.needsDisplay = true
        }

        context.coordinator.containerView = container
        context.coordinator.textView = textView
        context.coordinator.observeScrollBounds(of: container.scrollView)
        applyWordWrap(container: container, enabled: wordWrap)
        container.updateGutterMetrics(fontSize: fontSize)
        context.coordinator.scheduleHighlight()
        return container
    }

    public func updateNSView(_ nsView: NSView, context: Context) {
        context.coordinator.parent = self
        guard let container = nsView as? SqlEditorContainerNSView else { return }
        let textView = container.textView
        textView.onEscapeShortcut = onEscape

        var needsRehighlight = false
        if textView.string != text {
            textView.string = text
            textView.scrollToBeginningOfDocument(nil)
            container.updateGutterMetrics(fontSize: fontSize)
            needsRehighlight = true
        }
        if context.coordinator.lastDialect != dialect || context.coordinator.lastFontSize != fontSize {
            context.coordinator.lastDialect = dialect
            context.coordinator.lastFontSize = fontSize
            textView.font = SemanticTokens.sqlEditorNSFont(size: fontSize)
            container.updateGutterMetrics(fontSize: fontSize)
            needsRehighlight = true
        }
        if context.coordinator.lastWordWrap != wordWrap {
            context.coordinator.lastWordWrap = wordWrap
            applyWordWrap(container: container, enabled: wordWrap)
            container.gutterView.needsDisplay = true
        }
        if needsRehighlight {
            context.coordinator.scheduleHighlight()
        }
    }

    private func applyWordWrap(container: SqlEditorContainerNSView, enabled: Bool) {
        let scrollView = container.scrollView
        let textView = container.textView
        let huge = CGFloat.greatestFiniteMagnitude
        if enabled {
            scrollView.hasHorizontalScroller = false
            textView.isHorizontallyResizable = false
            textView.autoresizingMask = [.width]
            textView.textContainer?.widthTracksTextView = true
            let contentWidth = max(200, scrollView.contentSize.width)
            textView.textContainer?.containerSize = NSSize(width: contentWidth, height: huge)
            textView.frame.size.width = contentWidth
        } else {
            scrollView.hasHorizontalScroller = true
            textView.isHorizontallyResizable = true
            textView.autoresizingMask = []
            textView.textContainer?.widthTracksTextView = false
            textView.textContainer?.containerSize = NSSize(width: huge, height: huge)
            textView.maxSize = NSSize(width: huge, height: huge)
        }
    }

    @MainActor
    public final class Coordinator: NSObject {
        var parent: ReadOnlySqlCodeView
        weak var containerView: SqlEditorContainerNSView?
        weak var textView: SqlTextKit2TextView?
        var lastDialect: AppEngineKind
        var lastFontSize: CGFloat
        var lastWordWrap: Bool

        private let highlighter = BackgroundSqlHighlighter()
        private var revision: UInt64 = 0
        private var highlightTask: Task<Void, Never>?

        init(parent: ReadOnlySqlCodeView) {
            self.parent = parent
            lastDialect = parent.dialect
            lastFontSize = parent.fontSize
            lastWordWrap = parent.wordWrap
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

        func scheduleHighlight() {
            guard let textView else { return }
            revision &+= 1
            let currentRev = revision
            let snapshot = textView.string
            let dialect = parent.dialect
            let fontSize = parent.fontSize

            highlightTask?.cancel()
            highlightTask = Task { [weak self, highlighter] in
                guard !Task.isCancelled else { return }
                let result = await highlighter.highlight(
                    text: snapshot,
                    dialect: dialect,
                    revision: currentRev,
                    viewportUTF16Range: nil
                )
                guard !Task.isCancelled else { return }
                await MainActor.run {
                    guard let self, self.revision == result.revision, let view = self.textView else {
                        return
                    }
                    view.applyHighlightResult(result, fontSize: fontSize)
                    self.containerView?.gutterView.needsDisplay = true
                }
            }
        }
    }
}
