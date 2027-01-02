import AppKit
import Foundation

/// Semantic SQL syntax categories mapped exclusively to system semantic colors via `SemanticTokens`.
public enum SqlHighlightKind: Sendable, Equatable {
    case keyword
    case string
    case dollarString
    case identifier
    case comment
    case number
    case unterminated
}

/// Single UTF-16 token highlight span produced off the main thread.
public struct SqlHighlightSpan: Sendable, Equatable {
    public let utf16Location: Int
    public let utf16Length: Int
    public let kind: SqlHighlightKind

    public var nsRange: NSRange {
        NSRange(location: utf16Location, length: utf16Length)
    }

    public init(utf16Location: Int, utf16Length: Int, kind: SqlHighlightKind) {
        self.utf16Location = utf16Location
        self.utf16Length = utf16Length
        self.kind = kind
    }
}

/// Tokenization output returned by any `SqlTokenizing` implementation.
public struct SqlTokenizeOutput: Sendable, Equatable {
    public let spans: [SqlHighlightSpan]
    public let viewportWindowed: Bool
    public let degradedPlain: Bool

    public init(spans: [SqlHighlightSpan], viewportWindowed: Bool, degradedPlain: Bool) {
        self.spans = spans
        self.viewportWindowed = viewportWindowed
        self.degradedPlain = degradedPlain
    }
}

/// Result of a background SQL highlight pass bound to a monotonic `documentRevision`.
public struct SqlHighlightResult: Sendable, Equatable {
    public let revision: UInt64
    public let spans: [SqlHighlightSpan]
    public let degradedToViewportOnly: Bool
    public let degradedToPlainText: Bool
    public let elapsedMs: Double

    public init(
        revision: UInt64,
        spans: [SqlHighlightSpan],
        degradedToViewportOnly: Bool,
        degradedToPlainText: Bool,
        elapsedMs: Double
    ) {
        self.revision = revision
        self.spans = spans
        self.degradedToViewportOnly = degradedToViewportOnly
        self.degradedToPlainText = degradedToPlainText
        self.elapsedMs = elapsedMs
    }
}

/// Extensible tokenizer protocol (allows plugging in Tree-sitter AST or lightweight dual-dialect scanner).
public protocol SqlTokenizing: Sendable {
    func tokenize(
        text: String,
        dialect: AppEngineKind,
        viewportUTF16Range: NSRange?
    ) -> SqlTokenizeOutput
}

/// Deterministic, zero-dependency, MIT-clean MySQL 8.4 + PostgreSQL 17 SQL syntax tokenizer (ADR-0010).
public struct DualDialectSqlTokenizer: SqlTokenizing, Sendable {
    public static let viewportThresholdBytes = 512 * 1024
    public static let viewportThresholdLines = 5000
    public static let plainTextCeilingBytes = 4 * 1024 * 1024
    public static let viewportPaddingUTF16 = 8192

    public init() {}

    public func tokenize(
        text: String,
        dialect: AppEngineKind,
        viewportUTF16Range: NSRange?
    ) -> SqlTokenizeOutput {
        if text.utf8.count > Self.plainTextCeilingBytes {
            return SqlTokenizeOutput(spans: [], viewportWindowed: false, degradedPlain: true)
        }

        let units = Array(text.utf16)
        guard !units.isEmpty else {
            return SqlTokenizeOutput(spans: [], viewportWindowed: false, degradedPlain: false)
        }

        let isLarge = isLargeDocument(text: text, units: units)
        var scanStart = 0
        var scanEnd = units.count
        var viewportWindowed = false

        if isLarge, let viewport = viewportUTF16Range, viewport.location != NSNotFound {
            let low = max(0, viewport.location - Self.viewportPaddingUTF16)
            let high = min(units.count, viewport.location + viewport.length + Self.viewportPaddingUTF16)
            scanStart = snapToLineStart(units: units, index: low)
            scanEnd = high
            viewportWindowed = true
        }

        let scanner = SqlSyntaxScanner(units: units, end: scanEnd, dialect: dialect)
        let spans = scanner.scan(from: scanStart)
        return SqlTokenizeOutput(spans: spans, viewportWindowed: viewportWindowed, degradedPlain: false)
    }

    private func isLargeDocument(text: String, units: [UInt16]) -> Bool {
        if text.utf8.count > Self.viewportThresholdBytes {
            return true
        }
        var lineCount = 1
        for unit in units where unit == 0x0A {
            lineCount += 1
            if lineCount > Self.viewportThresholdLines {
                return true
            }
        }
        return false
    }

    private func snapToLineStart(units: [UInt16], index: Int) -> Int {
        var idx = index
        while idx > 0, units[idx - 1] != 0x0A {
            idx -= 1
        }
        return idx
    }
}

/// Serial background actor computing SQL syntax highlight spans off the main thread.
public actor BackgroundSqlHighlighter {
    private let tokenizer: any SqlTokenizing

    public init(tokenizer: any SqlTokenizing = DualDialectSqlTokenizer()) {
        self.tokenizer = tokenizer
    }

    public func highlight(
        text: String,
        dialect: AppEngineKind,
        revision: UInt64,
        viewportUTF16Range: NSRange?
    ) -> SqlHighlightResult {
        let clockStart = ContinuousClock.now
        let output = tokenizer.tokenize(
            text: text,
            dialect: dialect,
            viewportUTF16Range: viewportUTF16Range
        )
        let elapsed = clockStart.duration(to: .now)
        let elapsedMs = Double(elapsed.components.seconds) * 1000.0
            + Double(elapsed.components.attoseconds) / 1e15
        return SqlHighlightResult(
            revision: revision,
            spans: output.spans,
            degradedToViewportOnly: output.viewportWindowed,
            degradedToPlainText: output.degradedPlain,
            elapsedMs: elapsedMs
        )
    }
}
