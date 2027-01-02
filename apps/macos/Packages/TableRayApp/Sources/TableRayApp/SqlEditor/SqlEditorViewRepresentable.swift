import AppKit
import SwiftUI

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
    public let tabId: String?
    public let dialect: AppEngineKind
    public let fontSize: CGFloat
    public let jumpTarget: SqlJumpTarget?
    public let completionMetadataProvider: (() -> SqlCompletionMetadata)?
    public let onSelectionChange: (NSRange) -> Void
    public let onRunShortcut: () -> Void
    public let onRunScriptShortcut: () -> Void
    public let onCancelShortcut: () -> Void
    public let onEscapeShortcut: () -> Void

    public init(
        text: Binding<String>,
        tabId: String? = nil,
        dialect: AppEngineKind,
        fontSize: CGFloat = 13,
        jumpTarget: SqlJumpTarget? = nil,
        completionMetadataProvider: (() -> SqlCompletionMetadata)? = nil,
        onSelectionChange: @escaping (NSRange) -> Void,
        onRunShortcut: @escaping () -> Void,
        onRunScriptShortcut: @escaping () -> Void = {},
        onCancelShortcut: @escaping () -> Void,
        onEscapeShortcut: @escaping () -> Void
    ) {
        _text = text
        self.tabId = tabId
        self.dialect = dialect
        self.fontSize = fontSize
        self.jumpTarget = jumpTarget
        self.completionMetadataProvider = completionMetadataProvider
        self.onSelectionChange = onSelectionChange
        self.onRunShortcut = onRunShortcut
        self.onRunScriptShortcut = onRunScriptShortcut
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
        textView.completionDialect = dialect
        textView.completionMetadataProvider = completionMetadataProvider
        textView.onRunShortcut = onRunShortcut
        textView.onRunScriptShortcut = onRunScriptShortcut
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
        textView.completionDialect = dialect
        textView.completionMetadataProvider = completionMetadataProvider
        textView.onRunShortcut = onRunShortcut
        textView.onRunScriptShortcut = onRunScriptShortcut
        textView.onCancelShortcut = onCancelShortcut
        textView.onEscapeShortcut = onEscapeShortcut
        textView.onSelectionOrCursorChanged = { [weak container] range in
            container?.gutterView.needsDisplay = true
            onSelectionChange(range)
        }

        if context.coordinator.lastTabId != tabId {
            context.coordinator.lastTabId = tabId
            textView.dismissCompletion()
        }

        if textView.string != text, !textView.hasMarkedText() {
            textView.dismissCompletion()
            let prevSel = textView.selectedRange()
            textView.string = text
            let maxLen = (text as NSString).length
            let clampedLoc = min(prevSel.location, maxLen)
            let clampedLen = min(prevSel.length, maxLen - clampedLoc)
            textView.setSelectedRange(NSRange(location: clampedLoc, length: clampedLen))
            container.updateGutterMetrics(fontSize: fontSize)
            context.coordinator.scheduleHighlight(immediate: true)
        } else if context.coordinator.lastDialect != dialect || context.coordinator.lastFontSize != fontSize {
            if context.coordinator.lastDialect != dialect {
                textView.dismissCompletion()
            }
            context.coordinator.lastDialect = dialect
            context.coordinator.lastFontSize = fontSize
            textView.font = SemanticTokens.sqlEditorNSFont(size: fontSize)
            container.updateGutterMetrics(fontSize: fontSize)
            context.coordinator.scheduleHighlight(immediate: true)
        }

        if let target = jumpTarget, target.token != context.coordinator.lastJumpToken {
            context.coordinator.lastJumpToken = target.token
            textView.dismissCompletion()
            textView.jumpTo(line: target.line, column: target.column)
            container.gutterView.needsDisplay = true
        }
    }

    public static func dismantleNSView(_ nsView: NSView, coordinator: Coordinator) {
        if let container = nsView as? SqlEditorContainerNSView {
            container.textView.dismissCompletion()
        }
        coordinator.tearDown()
    }

    @MainActor
    public final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: SqlEditorViewRepresentable
        weak var containerView: SqlEditorContainerNSView?
        weak var textView: SqlTextKit2TextView?
        var lastTabId: String?
        var lastDialect: AppEngineKind
        var lastFontSize: CGFloat
        var lastJumpToken: UInt64 = 0

        private let highlighter = BackgroundSqlHighlighter()
        private var revision: UInt64 = 0
        private var highlightTask: Task<Void, Never>?
        private var scrollObserverToken: NSObjectProtocol?

        init(parent: SqlEditorViewRepresentable) {
            self.parent = parent
            lastTabId = parent.tabId
            lastDialect = parent.dialect
            lastFontSize = parent.fontSize
        }

        func tearDown() {
            highlightTask?.cancel()
            highlightTask = nil
            if let token = scrollObserverToken {
                NotificationCenter.default.removeObserver(token)
                scrollObserverToken = nil
            }
        }

        func observeScrollBounds(of scrollView: NSScrollView) {
            if let token = scrollObserverToken {
                NotificationCenter.default.removeObserver(token)
            }
            scrollObserverToken = NotificationCenter.default.addObserver(
                forName: NSView.boundsDidChangeNotification,
                object: scrollView.contentView,
                queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.handleScrollBoundsDidChange()
                }
            }
        }

        private func handleScrollBoundsDidChange() {
            containerView?.gutterView.needsDisplay = true
            if textView?.completionPanel.isVisible == true {
                textView?.dismissCompletion()
            }
        }

        public func textDidChange(_ notification: Notification) {
            guard let textView = notification.object as? SqlTextKit2TextView else { return }
            if !textView.hasMarkedText() {
                parent.text = textView.string
                if !textView.isApplyingCompletion {
                    textView.scheduleCompletion(immediate: false)
                }
            } else {
                textView.dismissCompletion()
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
