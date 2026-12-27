import Foundation

/// UTF-16 SQL lexer backing `DualDialectSqlTokenizer` (MySQL 8.4 + PostgreSQL 17).
struct SqlSyntaxScanner {
    let units: [UInt16]
    let end: Int
    let dialect: AppDialect

    private static let sqlKeywords: Set<String> = [
        "SELECT", "FROM", "WHERE", "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE",
        "CREATE", "ALTER", "DROP", "TRUNCATE", "TABLE", "VIEW", "INDEX", "SCHEMA", "DATABASE",
        "JOIN", "INNER", "LEFT", "RIGHT", "FULL", "OUTER", "CROSS", "ON", "USING", "AS",
        "AND", "OR", "NOT", "IN", "IS", "NULL", "TRUE", "FALSE", "LIKE", "ILIKE", "BETWEEN",
        "EXISTS", "CASE", "WHEN", "THEN", "ELSE", "END", "GROUP", "BY", "HAVING", "ORDER",
        "ASC", "DESC", "NULLS", "FIRST", "LAST", "LIMIT", "OFFSET", "FETCH", "NEXT", "ROWS",
        "ONLY", "UNION", "INTERSECT", "EXCEPT", "ALL", "DISTINCT", "WITH", "RECURSIVE",
        "BEGIN", "START", "TRANSACTION", "COMMIT", "ROLLBACK", "SAVEPOINT", "RELEASE",
        "WORK", "READ", "WRITE", "ISOLATION", "LEVEL", "RETURNING", "CONFLICT", "DO",
        "NOTHING", "PRIMARY", "KEY", "FOREIGN", "REFERENCES", "UNIQUE", "CHECK", "DEFAULT",
        "CONSTRAINT", "FOR", "SHARE", "NOWAIT", "SKIP", "LOCKED", "EXPLAIN", "ANALYZE",
        "SHOW", "DESCRIBE", "USE", "CALL", "FUNCTION", "PROCEDURE", "TRIGGER", "DECLARE",
        "IF", "LOOP", "WHILE", "RETURN", "LANGUAGE", "PLPGSQL", "SQL", "REPLACE", "TEMP",
        "TEMPORARY", "CHARACTERISTICS", "SESSION", "LOCAL", "GLOBAL", "SEARCH_PATH",
        "BIGINT", "INT", "INTEGER", "SMALLINT", "NUMERIC", "DECIMAL", "VARCHAR", "TEXT",
        "BOOLEAN", "BOOL", "DATE", "TIMESTAMP", "TIMESTAMPTZ", "DATETIME", "JSON", "JSONB",
        "UUID", "BYTEA", "BLOB", "UNSIGNED", "AUTO_INCREMENT", "GENERATED", "ALWAYS", "STORED",
    ]

    func scan(from start: Int) -> [SqlHighlightSpan] {
        var spans: [SqlHighlightSpan] = []
        spans.reserveCapacity(min(4096, (end - start) / 8 + 16))
        var idx = start

        while idx < end {
            let unit = units[idx]
            if Self.isWhitespace(unit) {
                idx += 1
                continue
            }
            if let nextIdx = tryScanComment(at: idx, spans: &spans) {
                idx = nextIdx
                continue
            }
            if let nextIdx = tryScanStringOrIdent(at: idx, spans: &spans) {
                idx = nextIdx
                continue
            }
            if let nextIdx = tryScanNumberOrKeyword(at: idx, spans: &spans) {
                idx = nextIdx
                continue
            }
            idx += 1
        }
        return spans
    }

    private func tryScanComment(at idx: Int, spans: inout [SqlHighlightSpan]) -> Int? {
        let unit = units[idx]
        if unit == 0x2D, idx + 1 < end, units[idx + 1] == 0x2D {
            let nextIdx = scanUntilNewline(from: idx + 2)
            spans.append(SqlHighlightSpan(utf16Location: idx, utf16Length: nextIdx - idx, kind: .comment))
            return nextIdx
        }
        if dialect == .mysql84, unit == 0x23 {
            let nextIdx = scanUntilNewline(from: idx + 1)
            spans.append(SqlHighlightSpan(utf16Location: idx, utf16Length: nextIdx - idx, kind: .comment))
            return nextIdx
        }
        if unit == 0x2F, idx + 1 < end, units[idx + 1] == 0x2A {
            let (nextIdx, closed) = scanBlockComment(from: idx, nested: dialect == .postgres17)
            let kind: SqlHighlightKind = closed ? .comment : .unterminated
            spans.append(SqlHighlightSpan(utf16Location: idx, utf16Length: nextIdx - idx, kind: kind))
            return nextIdx
        }
        return nil
    }

    private func tryScanStringOrIdent(at idx: Int, spans: inout [SqlHighlightSpan]) -> Int? {
        let unit = units[idx]
        if dialect == .postgres17, unit == 0x45 || unit == 0x65, idx + 1 < end, units[idx + 1] == 0x27 {
            let (nextIdx, closed) = scanSingleQuoted(from: idx + 1, backslashEscape: true)
            let kind: SqlHighlightKind = closed ? .string : .unterminated
            spans.append(SqlHighlightSpan(utf16Location: idx, utf16Length: nextIdx - idx, kind: kind))
            return nextIdx
        }
        if unit == 0x27 {
            let (nextIdx, closed) = scanSingleQuoted(from: idx, backslashEscape: dialect == .mysql84)
            let kind: SqlHighlightKind = closed ? .string : .unterminated
            spans.append(SqlHighlightSpan(utf16Location: idx, utf16Length: nextIdx - idx, kind: kind))
            return nextIdx
        }
        if dialect == .postgres17, unit == 0x24, let tagEnd = matchDollarTag(from: idx) {
            let (nextIdx, closed) = scanDollarQuoted(from: idx, tagEnd: tagEnd)
            let kind: SqlHighlightKind = closed ? .dollarString : .unterminated
            spans.append(SqlHighlightSpan(utf16Location: idx, utf16Length: nextIdx - idx, kind: kind))
            return nextIdx
        }
        if unit == 0x22 || (dialect == .mysql84 && unit == 0x60) {
            let (nextIdx, closed) = scanDelimitedIdentifier(from: idx, quote: unit)
            let kind: SqlHighlightKind = closed ? .identifier : .unterminated
            spans.append(SqlHighlightSpan(utf16Location: idx, utf16Length: nextIdx - idx, kind: kind))
            return nextIdx
        }
        return nil
    }

    private func tryScanNumberOrKeyword(at idx: Int, spans: inout [SqlHighlightSpan]) -> Int? {
        let unit = units[idx]
        if unit >= 0x30, unit <= 0x39 {
            var curIdx = idx + 1
            while curIdx < end {
                let cur = units[curIdx]
                if (cur >= 0x30 && cur <= 0x39) || cur == 0x2E || cur == 0x5F {
                    curIdx += 1
                } else {
                    break
                }
            }
            spans.append(SqlHighlightSpan(utf16Location: idx, utf16Length: curIdx - idx, kind: .number))
            return curIdx
        }
        if Self.isWordStart(unit) {
            var curIdx = idx + 1
            while curIdx < end, Self.isWordContinue(units[curIdx]) {
                curIdx += 1
            }
            if let word = asciiUpperWord(start: idx, end: curIdx), Self.sqlKeywords.contains(word) {
                spans.append(SqlHighlightSpan(utf16Location: idx, utf16Length: curIdx - idx, kind: .keyword))
            }
            return curIdx
        }
        return nil
    }

    private func scanUntilNewline(from start: Int) -> Int {
        var idx = start
        while idx < end, units[idx] != 0x0A {
            idx += 1
        }
        return idx
    }

    private func scanBlockComment(from start: Int, nested: Bool) -> (Int, Bool) {
        var idx = start + 2
        var depth = 1
        while idx < end {
            if nested, units[idx] == 0x2F, idx + 1 < end, units[idx + 1] == 0x2A {
                depth += 1
                idx += 2
                continue
            }
            if units[idx] == 0x2A, idx + 1 < end, units[idx + 1] == 0x2F {
                depth -= 1
                idx += 2
                if depth == 0 {
                    return (idx, true)
                }
                continue
            }
            idx += 1
        }
        return (end, false)
    }

    private func scanSingleQuoted(from start: Int, backslashEscape: Bool) -> (Int, Bool) {
        var idx = start + 1
        while idx < end {
            let cur = units[idx]
            if backslashEscape, cur == 0x5C {
                idx = min(end, idx + 2)
                continue
            }
            if cur == 0x27 {
                if idx + 1 < end, units[idx + 1] == 0x27 {
                    idx += 2
                    continue
                }
                return (idx + 1, true)
            }
            idx += 1
        }
        return (end, false)
    }

    private func scanDelimitedIdentifier(from start: Int, quote: UInt16) -> (Int, Bool) {
        var idx = start + 1
        while idx < end {
            if units[idx] == quote {
                if idx + 1 < end, units[idx + 1] == quote {
                    idx += 2
                    continue
                }
                return (idx + 1, true)
            }
            idx += 1
        }
        return (end, false)
    }

    private func matchDollarTag(from start: Int) -> Int? {
        var idx = start + 1
        if idx < end, units[idx] == 0x24 {
            return idx + 1
        }
        if idx >= end || !Self.isWordStart(units[idx]) {
            return nil
        }
        idx += 1
        while idx < end, Self.isWordContinue(units[idx]) {
            idx += 1
        }
        return (idx < end && units[idx] == 0x24) ? (idx + 1) : nil
    }

    private func scanDollarQuoted(from start: Int, tagEnd: Int) -> (Int, Bool) {
        let tagLen = tagEnd - start
        var idx = tagEnd
        while idx + tagLen <= end {
            if units[idx] == 0x24 {
                var matched = true
                for offset in 0 ..< tagLen where units[idx + offset] != units[start + offset] {
                    matched = false
                    break
                }
                if matched {
                    return (idx + tagLen, true)
                }
            }
            idx += 1
        }
        return (end, false)
    }

    private func asciiUpperWord(start: Int, end: Int) -> String? {
        let len = end - start
        guard len >= 2, len <= 24 else { return nil }
        var bytes = [UInt8]()
        bytes.reserveCapacity(len)
        for idx in start ..< end {
            let unit = units[idx]
            guard unit < 0x80 else { return nil }
            let byte = UInt8(unit)
            bytes.append((byte >= 0x61 && byte <= 0x7A) ? (byte - 32) : byte)
        }
        return String(bytes: bytes, encoding: .ascii)
    }

    private static func isWhitespace(_ unit: UInt16) -> Bool {
        unit == 0x20 || unit == 0x09 || unit == 0x0A || unit == 0x0D
    }

    private static func isWordStart(_ unit: UInt16) -> Bool {
        (unit >= 0x41 && unit <= 0x5A) || (unit >= 0x61 && unit <= 0x7A) || unit == 0x5F
    }

    private static func isWordContinue(_ unit: UInt16) -> Bool {
        isWordStart(unit) || (unit >= 0x30 && unit <= 0x39)
    }
}
