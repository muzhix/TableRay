import AppKit
import Foundation

/// Pure 1-based cursor and selection coordinate summary for the SQL editor bottom bar.
public struct SqlCursorPosition: Sendable, Equatable {
    public let line: Int
    public let column: Int
    public let location: Int
    public let selectionLength: Int

    public init(line: Int, column: Int, location: Int, selectionLength: Int) {
        self.line = line
        self.column = column
        self.location = location
        self.selectionLength = selectionLength
    }

    public var statusSummary: String {
        if selectionLength > 0 {
            return "行 \(String(line)), 列 \(String(column)) · 已选 \(String(selectionLength)) 字符"
        }
        return "行 \(String(line)), 列 \(String(column))"
    }
}

public enum SqlCursorMetrics {
    /// Computes 1-based `(line, column)` from a UTF-16 selection range in `text`.
    public static func position(in text: String, selectionUTF16: NSRange) -> SqlCursorPosition {
        let nsText = text as NSString
        let clampedLoc = max(0, min(nsText.length, selectionUTF16.location))
        let clampedLen = max(0, min(nsText.length - clampedLoc, selectionUTF16.length))

        var line = 1
        var lastLineStart = 0
        var idx = 0
        while idx < clampedLoc {
            if nsText.character(at: idx) == 10 { // '\n'
                line += 1
                lastLineStart = idx + 1
            }
            idx += 1
        }
        let column = (clampedLoc - lastLineStart) + 1
        return SqlCursorPosition(
            line: line,
            column: column,
            location: clampedLoc,
            selectionLength: clampedLen
        )
    }

    /// Computes gutter width in points for a given total line count.
    public static func gutterWidth(lineCount: Int) -> CGFloat {
        let digits = String(max(1, lineCount)).count
        return max(38, CGFloat(22 + digits * 8))
    }
}

/// Read-only TextKit 2 compatible line-number gutter (`ADR-0010`: zero mutations to `NSTextStorage` or `UndoManager`).
@MainActor
final class SqlLineNumberGutterView: NSView {
    weak var textView: SqlTextKit2TextView?
    weak var scrollView: NSScrollView?
    var fontSize: CGFloat = 13

    override var isFlipped: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        clipsToBounds = true
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        nil
    }

    private struct GutterDrawContext {
        let nsText: NSString
        let currentLine: Int
        let insetTop: CGFloat
        let visibleRect: NSRect
        let layoutManager: NSTextLayoutManager
        let contentStorage: NSTextContentStorage
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        let fillRect = dirtyRect.intersection(bounds)
        guard !fillRect.isEmpty else { return }

        NSColor.textBackgroundColor.setFill()
        fillRect.fill()
        SemanticTokens.sqlGutterBackgroundNSColor.setFill()
        fillRect.fill()
        SemanticTokens.gridLineNSColor.setFill()
        NSRect(x: bounds.maxX - 0.5, y: fillRect.minY, width: 0.5, height: fillRect.height).fill()

        guard let textView, let scrollView,
              let layoutManager = textView.textLayoutManager,
              let contentStorage = textView.textContentStorage
        else { return }

        let visibleRect = scrollView.contentView.bounds
        let currentPos = SqlCursorMetrics.position(in: textView.string, selectionUTF16: textView.selectedRange())
        let ctx = GutterDrawContext(
            nsText: textView.string as NSString,
            currentLine: currentPos.line,
            insetTop: textView.textContainerInset.height,
            visibleRect: visibleRect,
            layoutManager: layoutManager,
            contentStorage: contentStorage
        )
        if ctx.nsText.length == 0 {
            drawLineNumber(
                1,
                yPos: ctx.insetTop - visibleRect.origin.y,
                lineHeight: ceil(SemanticTokens.sqlEditorNSFont(size: fontSize).pointSize * 1.45),
                isCurrent: true
            )
            return
        }
        let lastDrawnLine = drawVisibleFragments(ctx)
        drawTrailingNewlineIfNeeded(ctx, lastDrawnLine: lastDrawnLine)
    }

    private func drawVisibleFragments(_ ctx: GutterDrawContext) -> Int {
        let docStart = ctx.contentStorage.documentRange.location
        let startY = max(0, ctx.visibleRect.minY - ctx.insetTop)
        let startLocation = ctx.layoutManager.textLayoutFragment(for: CGPoint(x: 0, y: startY))?
            .rangeInElement.location ?? docStart
        let startOffset = max(0, min(ctx.nsText.length, ctx.contentStorage.offset(from: docStart, to: startLocation)))
        var lineNumber = countNewlines(in: ctx.nsText, upTo: startOffset) + 1
        var lastDrawnLine = 0

        ctx.layoutManager.enumerateTextLayoutFragments(
            from: startLocation,
            options: [.ensuresLayout]
        ) { fragment in
            let frameInGutter = fragment.layoutFragmentFrame.origin.y + ctx.insetTop - ctx.visibleRect.origin.y
            if frameInGutter > bounds.height + 40 {
                return false
            }
            let firstLineHeight = fragment.textLineFragments.first?.typographicBounds.height
                ?? fragment.layoutFragmentFrame.height
            if lineNumber != lastDrawnLine {
                drawLineNumber(
                    lineNumber,
                    yPos: frameInGutter,
                    lineHeight: firstLineHeight,
                    isCurrent: lineNumber == ctx.currentLine
                )
                lastDrawnLine = lineNumber
            }
            lineNumber += 1
            return true
        }
        return lastDrawnLine
    }

    private func drawTrailingNewlineIfNeeded(_ ctx: GutterDrawContext, lastDrawnLine: Int) {
        guard ctx.nsText.length > 0, ctx.nsText.character(at: ctx.nsText.length - 1) == 10 else { return }
        let totalLines = countNewlines(in: ctx.nsText, upTo: ctx.nsText.length) + 1
        guard totalLines > lastDrawnLine,
              let lastFrag = ctx.layoutManager.textLayoutFragment(for: ctx.contentStorage.documentRange.endLocation)
        else { return }
        let yPos = lastFrag.layoutFragmentFrame.maxY + ctx.insetTop - ctx.visibleRect.origin.y
        let lineH = lastFrag.textLineFragments.last?.typographicBounds.height ?? 18
        if yPos >= -lineH, yPos <= bounds.height + lineH {
            drawLineNumber(totalLines, yPos: yPos, lineHeight: lineH, isCurrent: totalLines == ctx.currentLine)
        }
    }

    private func countNewlines(in nsText: NSString, upTo limit: Int) -> Int {
        var count = 0
        var idx = 0
        while idx < limit {
            if nsText.character(at: idx) == 10 {
                count += 1
            }
            idx += 1
        }
        return count
    }

    private func drawLineNumber(_ number: Int, yPos: CGFloat, lineHeight: CGFloat, isCurrent: Bool) {
        let label = String(number) as NSString
        let font = SemanticTokens.sqlGutterNSFont(
            size: max(10, fontSize - 2),
            isCurrentLine: isCurrent
        )
        let color: NSColor = isCurrent ? .secondaryLabelColor : .tertiaryLabelColor
        let attrs: [NSAttributedString.Key: Any] = [
            .font: font,
            .foregroundColor: color,
        ]
        let size = label.size(withAttributes: attrs)
        let drawY = yPos + max(0, floor((lineHeight - size.height) / 2))
        let drawX = max(4, bounds.width - size.width - 10)
        label.draw(at: CGPoint(x: drawX, y: drawY), withAttributes: attrs)
    }
}

/// Container hosting the read-only line-number gutter side-by-side with the TextKit 2 scroll view.
@MainActor
final class SqlEditorContainerNSView: NSView {
    let gutterView = SqlLineNumberGutterView()
    let scrollView = NSScrollView()
    let textView: SqlTextKit2TextView
    private var gutterWidth: CGFloat = 42

    override init(frame frameRect: NSRect) {
        textView = SqlTextKit2TextView.makeTextKit2Editor(
            frame: NSRect(x: 0, y: 0, width: max(300, frameRect.width - 42), height: max(200, frameRect.height))
        )
        super.init(frame: frameRect)
        wantsLayer = true
        clipsToBounds = true
        scrollView.wantsLayer = true
        scrollView.clipsToBounds = true
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.borderType = .noBorder
        scrollView.documentView = textView
        scrollView.contentView.postsBoundsChangedNotifications = true

        gutterView.textView = textView
        gutterView.scrollView = scrollView

        addSubview(gutterView)
        addSubview(scrollView)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        nil
    }

    override func layout() {
        super.layout()
        let width = gutterWidth
        gutterView.frame = NSRect(x: 0, y: 0, width: width, height: bounds.height)
        scrollView.frame = NSRect(x: width, y: 0, width: max(0, bounds.width - width), height: bounds.height)
        gutterView.needsDisplay = true
    }

    func updateGutterMetrics(fontSize: CGFloat) {
        gutterView.fontSize = fontSize
        let lineCount = textView.string.reduce(into: 1) { count, char in
            if char == "\n" { count += 1 }
        }
        let targetWidth = SqlCursorMetrics.gutterWidth(lineCount: lineCount)
        if abs(targetWidth - gutterWidth) > 0.5 {
            gutterWidth = targetWidth
            needsLayout = true
        }
        gutterView.needsDisplay = true
    }
}
