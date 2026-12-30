import AppKit
import SwiftUI

/// Date-bucket grouping and card row for sidebar Query History (`docs/sidebar-queries-history-design.md §5`).
public enum QueryHistoryDateBucket: String, CaseIterable, Sendable, Identifiable {
    case today = "今天"
    case yesterday = "昨天"
    case last7Days = "最近 7 天"
    case earlier = "更早"

    public var id: String { rawValue }
}

public struct QueryHistorySection: Sendable, Identifiable {
    public let bucket: QueryHistoryDateBucket
    public let entries: [AppQueryHistoryEntry]

    public var id: String { bucket.rawValue }
}

public enum QueryHistoryDateGrouper {
    public static func group(
        _ entries: [AppQueryHistoryEntry],
        now: Date = Date(),
        calendar: Calendar = .current
    ) -> [QueryHistorySection] {
        var buckets: [QueryHistoryDateBucket: [AppQueryHistoryEntry]] = [:]
        let startOfToday = calendar.startOfDay(for: now)
        let startOfYesterday = calendar.date(byAdding: .day, value: -1, to: startOfToday) ?? startOfToday
        let startOfLast7Days = calendar.date(byAdding: .day, value: -7, to: startOfToday) ?? startOfToday

        for entry in entries {
            let bucket: QueryHistoryDateBucket = if let date = parseRFC3339(entry.executedAt) {
                if date >= startOfToday {
                    .today
                } else if date >= startOfYesterday {
                    .yesterday
                } else if date >= startOfLast7Days {
                    .last7Days
                } else {
                    .earlier
                }
            } else {
                .earlier
            }
            buckets[bucket, default: []].append(entry)
        }

        return QueryHistoryDateBucket.allCases.compactMap { bucket in
            guard let items = buckets[bucket], !items.isEmpty else { return nil }
            return QueryHistorySection(bucket: bucket, entries: items)
        }
    }

    private static let isoWithFraction = Date.ISO8601FormatStyle(includingFractionalSeconds: true)
    private static let isoPlain = Date.ISO8601FormatStyle(includingFractionalSeconds: false)

    public static func formattedTimestamp(
        _ rfc3339: String,
        now: Date = Date(),
        calendar: Calendar = .current
    ) -> String {
        guard let date = parseRFC3339(rfc3339) else { return "" }
        let comps = calendar.dateComponents([.month, .day, .hour, .minute, .second], from: date)
        let hour = comps.hour ?? 0
        let minute = comps.minute ?? 0
        if calendar.isDate(date, inSameDayAs: now) {
            let second = comps.second ?? 0
            return String(format: "%02d:%02d:%02d", hour, minute, second)
        }
        let month = comps.month ?? 1
        let day = comps.day ?? 1
        return String(format: "%02d-%02d %02d:%02d", month, day, hour, minute)
    }

    private static func parseRFC3339(_ raw: String) -> Date? {
        if let date = try? isoWithFraction.parse(raw) { return date }
        return try? isoPlain.parse(raw)
    }
}

struct HistoryCardRowView: View {
    let entry: AppQueryHistoryEntry
    let isExpanded: Bool
    let canInsertIntoActiveSql: Bool
    let onToggleExpand: () -> Void
    let onOpenInNewTab: () -> Void
    let onInsertIntoCurrent: () -> Void
    let onCopySql: () -> Void
    let onFavorite: () -> Void
    let onDelete: () -> Void

    @State private var isHovering = false

    private var isUnknownDisconnect: Bool {
        let lower = entry.executionStatus.lowercased()
        return lower.contains("unknown") || lower.contains("disconnect") || entry.verificationId != nil
    }

    private var isSuccess: Bool {
        let lower = entry.executionStatus.lowercased()
        return !isUnknownDisconnect && (lower.contains("ok") || lower.contains("success") || lower == "completed")
    }

    private var statusSymbol: String {
        if isUnknownDisconnect { return "exclamationmark.triangle.fill" }
        return isSuccess ? "checkmark.circle.fill" : "xmark.circle.fill"
    }

    private var statusColor: Color {
        if isUnknownDisconnect { return SemanticTokens.warningAccent }
        return isSuccess ? SemanticTokens.successAccent : SemanticTokens.dangerAccent
    }

    private var dbLabel: String {
        if let schema = entry.schemaName, !schema.isEmpty {
            return "\(entry.databaseName).\(schema)"
        }
        return entry.databaseName.isEmpty ? "默认库" : entry.databaseName
    }

    private var trimmedSql: String {
        entry.sqlText.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var needsExpandedScroll: Bool {
        if trimmedSql.count > 320 { return true }
        let lineCount = trimmedSql.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline).count
        return lineCount > 6
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            if isExpanded {
                if needsExpandedScroll {
                    ScrollView {
                        Text(verbatim: trimmedSql)
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(SemanticTokens.primaryText)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .textSelection(.enabled)
                    }
                    .frame(maxHeight: 160)
                } else {
                    Text(verbatim: trimmedSql)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(SemanticTokens.primaryText)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .textSelection(.enabled)
                }
            } else {
                Text(verbatim: trimmedSql)
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(SemanticTokens.primaryText)
                    .lineLimit(3)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }

            metaRow

            if isExpanded {
                if let err = entry.errorSummary, !err.isEmpty {
                    Text(verbatim: "错误：\(err)")
                        .font(.system(size: 10.5))
                        .foregroundStyle(SemanticTokens.dangerAccent)
                        .lineLimit(3)
                }
                if isUnknownDisconnect {
                    Text("连接中断时未收到终态应答，结果待核实（不自动重放）。")
                        .font(.system(size: 10.5))
                        .foregroundStyle(SemanticTokens.warningAccent)
                }
                Divider()
                actionRow
            }
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            isExpanded || isHovering
                ? SemanticTokens.elevatedCardHoverSurface
                : SemanticTokens.elevatedCardSurface,
            in: RoundedRectangle(cornerRadius: 6)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 6)
                .strokeBorder(
                    isUnknownDisconnect
                        ? SemanticTokens.bannerWarningBorder
                        : (isExpanded ? SemanticTokens.borderDefault : SemanticTokens.borderSubtle),
                    lineWidth: isUnknownDisconnect ? 1.0 : 0.5
                )
        )
        .contentShape(Rectangle())
        .onTapGesture {
            let clickCount = NSApp.currentEvent?.clickCount ?? 1
            if clickCount >= 2 {
                onOpenInNewTab()
            } else {
                onToggleExpand()
            }
        }
        .onHover { isHovering = $0 }
        .contextMenu {
            Button("在新 SQL 标签中打开", action: onOpenInNewTab)
            Button("插入到当前 SQL 标签", action: onInsertIntoCurrent)
                .disabled(!canInsertIntoActiveSql)
            Button("复制完整 SQL", action: onCopySql)
            Button("收藏到查询列表…", action: onFavorite)
            Divider()
            Button("删除此条历史", role: .destructive, action: onDelete)
        }
        .help("单击展开完整 SQL 与操作；双击在新 SQL 标签中打开（绝不自动执行）")
    }

    private var metaRow: some View {
        HStack(spacing: 5) {
            Image(systemName: statusSymbol)
                .font(.system(size: 9.5))
                .foregroundStyle(statusColor)
            Text(verbatim: dbLabel)
                .font(.system(size: 10.5, design: .monospaced))
                .foregroundStyle(SemanticTokens.secondaryText)
                .lineLimit(1)
            Spacer(minLength: 4)
            let timeStr = QueryHistoryDateGrouper.formattedTimestamp(entry.executedAt)
            if !timeStr.isEmpty {
                Text(verbatim: timeStr)
                    .font(.system(size: 10).monospacedDigit())
                    .foregroundStyle(SemanticTokens.tertiaryText)
            }
            if isUnknownDisconnect {
                Text("待核实")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(SemanticTokens.warningAccent)
            } else {
                Text(verbatim: "\(entry.durationMs) ms")
                    .font(.system(size: 10).monospacedDigit())
                    .foregroundStyle(SemanticTokens.tertiaryText)
                if let rows = entry.rowCount {
                    Text(verbatim: "\(rows)行")
                        .font(.system(size: 10).monospacedDigit())
                        .foregroundStyle(SemanticTokens.tertiaryText)
                }
            }
        }
    }

    private var actionRow: some View {
        HStack(spacing: 6) {
            Button("插入", action: onInsertIntoCurrent)
                .controlSize(.mini)
                .disabled(!canInsertIntoActiveSql)
            Button("新标签打开", action: onOpenInNewTab)
                .controlSize(.mini)
            Spacer(minLength: 2)
            Button(action: onCopySql) {
                Image(systemName: "doc.on.doc")
                    .font(.system(size: 10.5))
                    .frame(width: 20, height: 18)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .foregroundStyle(SemanticTokens.secondaryText)
            .help("复制完整 SQL")

            Button(action: onFavorite) {
                Image(systemName: "star")
                    .font(.system(size: 10.5))
                    .frame(width: 20, height: 18)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .foregroundStyle(SemanticTokens.warningAccent)
            .help("收藏到查询列表")
        }
    }
}
