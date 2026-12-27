import Foundation

/// Pure formatter presenting `AppTypedValue` sentinels without ever losing raw semantics.
public enum TypedValueFormatter {
    public struct CellDisplay: Sendable, Equatable {
        public let text: String
        public let isSentinel: Bool
        public let isNumeric: Bool
    }

    public static func gridDisplay(for value: AppTypedValue) -> CellDisplay {
        switch value {
        case .null:
            return CellDisplay(text: "NULL", isSentinel: true, isNumeric: false)
        case .emptyString:
            return CellDisplay(text: "空字符串", isSentinel: true, isNumeric: false)
        case .dbDefault:
            return CellDisplay(text: "DEFAULT", isSentinel: true, isNumeric: false)
        case let .int64(intVal):
            return CellDisplay(text: String(intVal), isSentinel: false, isNumeric: true)
        case let .uint64(uintVal):
            return CellDisplay(text: String(uintVal), isSentinel: false, isNumeric: true)
        case let .text(textVal):
            let singleLine = textVal.replacingOccurrences(of: "\n", with: " ↵ ")
            return CellDisplay(text: singleLine, isSentinel: false, isNumeric: false)
        default:
            return richGridDisplay(for: value)
        }
    }

    private static func richGridDisplay(for value: AppTypedValue) -> CellDisplay {
        switch value {
        case let .unloaded(byteLen, _):
            CellDisplay(
                text: "已省略 (\(formatBytes(byteLen)) · 点击加载)",
                isSentinel: true,
                isNumeric: false
            )
        case let .decimal(raw, _):
            CellDisplay(text: raw, isSentinel: false, isNumeric: true)
        case let .temporal(raw, _, _):
            CellDisplay(text: raw, isSentinel: false, isNumeric: true)
        case let .blob(bytes, totalLen):
            CellDisplay(
                text: "BLOB (\(formatBytes(totalLen)) · 0x\(hexPrefix(bytes)))",
                isSentinel: true,
                isNumeric: false
            )
        case let .unknown(rawBytes, dialectType):
            CellDisplay(
                text: "[\(dialectType)] 0x\(hexPrefix(rawBytes))",
                isSentinel: true,
                isNumeric: false
            )
        default:
            CellDisplay(text: "NULL", isSentinel: true, isNumeric: false)
        }
    }

    /// Exact raw text for clipboard copy or inspector display (never fabricates write SQL).
    public static func exactRawString(for value: AppTypedValue) -> String {
        switch value {
        case .null: "NULL"
        case .emptyString: ""
        case .dbDefault: "DEFAULT"
        case let .int64(intVal): String(intVal)
        case let .uint64(uintVal): String(uintVal)
        case let .text(textVal): textVal
        default: richExactRawString(for: value)
        }
    }

    private static func richExactRawString(for value: AppTypedValue) -> String {
        switch value {
        case let .unloaded(_, preview): preview ?? ""
        case let .decimal(raw, _): raw
        case let .temporal(raw, _, _): raw
        case let .blob(bytes, _): "0x" + bytes.map { String(format: "%02x", $0) }.joined()
        case let .unknown(rawBytes, _): "0x" + rawBytes.map { String(format: "%02x", $0) }.joined()
        default: ""
        }
    }

    public static func formatBytes(_ byteLen: UInt64) -> String {
        if byteLen >= 1024 * 1024 {
            return String(format: "%.1f MiB", Double(byteLen) / (1024.0 * 1024.0))
        }
        if byteLen >= 1024 {
            return String(format: "%.1f KiB", Double(byteLen) / 1024.0)
        }
        return "\(byteLen) B"
    }

    private static func hexPrefix(_ data: Data) -> String {
        data.prefix(8).map { String(format: "%02X", $0) }.joined()
    }
}
