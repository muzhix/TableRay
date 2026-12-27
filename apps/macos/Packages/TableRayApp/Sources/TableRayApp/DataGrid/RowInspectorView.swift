import AppKit
import SwiftUI

/// Reusable right-hand Row Inspector (320 pt default collapsed, non-focus-stealing, `DESIGN.md §4.1`).
/// Supports both live connected tables/SQL results and the offline synthetic demo store.
public struct GenericRowInspectorView: View {
    public let rowNumber: UInt64?
    public let columns: [AppColumnMeta]
    public let row: AppTypedRow?
    public let loadedFullValues: [String: AppTypedValue]
    public let rowCachePrefix: String
    public let loadingFullCellKey: String?
    public let onLoadFullValue: (AppColumnMeta) async -> AppTypedValue?
    public let onDismiss: () -> Void

    @State private var searchText = ""

    public init(
        rowNumber: UInt64?,
        columns: [AppColumnMeta],
        row: AppTypedRow?,
        loadedFullValues: [String: AppTypedValue] = [:],
        rowCachePrefix: String = "0",
        loadingFullCellKey: String? = nil,
        onLoadFullValue: @escaping (AppColumnMeta) async -> AppTypedValue?,
        onDismiss: @escaping () -> Void
    ) {
        self.rowNumber = rowNumber
        self.columns = columns
        self.row = row
        self.loadedFullValues = loadedFullValues
        self.rowCachePrefix = rowCachePrefix
        self.loadingFullCellKey = loadingFullCellKey
        self.onLoadFullValue = onLoadFullValue
        self.onDismiss = onDismiss
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            headerBar
            Divider()
            searchBar
            Divider()
            fieldList
        }
        .frame(minWidth: 260, maxWidth: .infinity, maxHeight: .infinity)
        .background(SemanticTokens.sidebarBackground)
    }

    private var headerBar: some View {
        HStack {
            Text("整行检查器")
                .font(.system(size: 12.5, weight: .semibold))
            Spacer()
            if let rowNumber {
                Text(verbatim: "第 \(String(rowNumber)) 行")
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 10.5, weight: .semibold))
            }
            .buttonStyle(.plain)
            .help("关闭检查器 (Esc)")
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .frame(height: 32)
    }

    private var searchBar: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.tertiaryText)
            TextField("过滤字段名…", text: $searchText)
                .textFieldStyle(.plain)
                .font(.system(size: 12))
            if !searchText.isEmpty {
                Button {
                    searchText = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                }
                .buttonStyle(.plain)
            }
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
    }

    @ViewBuilder
    private var fieldList: some View {
        if let row {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
                    ForEach(filteredColumns) { column in
                        fieldCard(row: row, column: column)
                    }
                }
                .padding(SemanticTokens.spacingSM)
            }
        } else {
            VStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "doc.text.magnifyingglass")
                    .font(.system(size: 24, weight: .light))
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Text("未选中数据行")
                    .font(.callout.weight(.medium))
                    .foregroundStyle(SemanticTokens.primaryText)
                Text("打开数据表或执行 SQL 后，点击网格中的任意一行即可在此查看完整字段值、格式化 JSON 与无损复制。")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, SemanticTokens.spacingLG)
                Text("快捷键：Space 开关 · Esc 收起")
                    .font(.caption2)
                    .foregroundStyle(SemanticTokens.tertiaryText)
                    .padding(.top, 2)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private var filteredColumns: [AppColumnMeta] {
        let query = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !query.isEmpty else { return columns }
        return columns.filter { $0.name.lowercased().contains(query) }
    }

    private func fieldCard(row: AppTypedRow, column: AppColumnMeta) -> some View {
        let colIdx = Int(column.ordinal)
        let baseValue = colIdx < row.values.count ? row.values[colIdx] : .null
        let cacheKey = "\(rowCachePrefix):\(column.ordinal)"
        let resolvedValue = loadedFullValues[cacheKey] ?? baseValue
        let isLoading = loadingFullCellKey == cacheKey

        return VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 6) {
                Text(verbatim: column.name)
                    .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                    .foregroundStyle(SemanticTokens.primaryText)
                Text(verbatim: column.dialectType)
                    .font(.system(size: 10.5, design: .monospaced))
                    .foregroundStyle(SemanticTokens.tertiaryText)
                    .lineLimit(1)
                Spacer()
                Button("复制") {
                    Task {
                        let valueToCopy = await onLoadFullValue(column) ?? resolvedValue
                        copyToPasteboard(TypedValueFormatter.exactRawString(for: valueToCopy))
                    }
                }
                .buttonStyle(.borderless)
                .font(.caption)
            }

            fieldBody(column: column, resolvedValue: resolvedValue, isLoading: isLoading)
        }
        .padding(8)
        .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 6))
        .overlay(
            RoundedRectangle(cornerRadius: 6)
                .strokeBorder(SemanticTokens.separator.opacity(0.55), lineWidth: 0.5)
        )
    }

    @ViewBuilder
    private func fieldBody(
        column: AppColumnMeta,
        resolvedValue: AppTypedValue,
        isLoading: Bool
    ) -> some View {
        if case let .unloaded(byteLen, preview) = resolvedValue {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingXS) {
                Text(verbatim: preview ?? "超长字段未加载")
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(3)
                Button(isLoading ? "加载中…" : "加载完整值 (\(TypedValueFormatter.formatBytes(byteLen)))") {
                    Task {
                        _ = await onLoadFullValue(column)
                    }
                }
                .disabled(isLoading)
                .controlSize(.small)
            }
        } else if resolvedValue == .null {
            Text("NULL")
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(SemanticTokens.tertiaryText)
        } else if resolvedValue == .emptyString {
            Text("空字符串 (0 字符)")
                .font(.caption.italic())
                .foregroundStyle(SemanticTokens.tertiaryText)
        } else {
            Text(verbatim: inspectorDisplayText(for: resolvedValue))
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
                .textSelection(.enabled)
                .lineLimit(16)
        }
    }

    private func inspectorDisplayText(for value: AppTypedValue) -> String {
        let raw = TypedValueFormatter.exactRawString(for: value)
        // Truncate inline SwiftUI Text render at 16 KiB so 8 MiB payloads never stall layout,
        // while Copy always puts the 100% lossless full value on the pasteboard.
        if raw.count > 16384 {
            let prefix = raw.prefix(16384)
            return "\(prefix)\n…（已加载完整值共 \(String(raw.count)) 字符，点击「复制」获取全部内容）"
        }
        return prettyPrintedJsonIfApplicable(raw) ?? raw
    }

    private func prettyPrintedJsonIfApplicable(_ raw: String) -> String? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count <= 16384,
              (trimmed.hasPrefix("{") && trimmed.hasSuffix("}"))
              || (trimmed.hasPrefix("[") && trimmed.hasSuffix("]")),
              let data = trimmed.data(using: .utf8),
              let jsonObject = try? JSONSerialization.jsonObject(with: data),
              let prettyData = try? JSONSerialization.data(
                  withJSONObject: jsonObject,
                  options: [.prettyPrinted, .sortedKeys]
              )
        else { return nil }
        return String(data: prettyData, encoding: .utf8)
    }

    private func copyToPasteboard(_ text: String) {
        let board = NSPasteboard.general
        board.clearContents()
        board.setString(text, forType: .string)
    }
}

/// Convenience wrapper binding `GenericRowInspectorView` to `ConnectedWorkspaceController` active tab.
struct ConnectedRowInspectorView: View {
    @Bindable var controller: ConnectedWorkspaceController

    var body: some View {
        switch controller.activeTab {
        case let .table(state):
            let rowIdx = state.selectedRowIndex
            let selectedRow: AppTypedRow? = if let idx = rowIdx, idx < state.rows.count {
                state.rows[idx]
            } else {
                nil
            }
            GenericRowInspectorView(
                rowNumber: rowIdx.map { state.pageOffset + UInt64($0 + 1) },
                columns: state.columns,
                row: selectedRow,
                loadedFullValues: state.loadedFullValues,
                rowCachePrefix: rowIdx.map(String.init) ?? "0",
                onLoadFullValue: { col in
                    guard let idx = rowIdx else { return nil }
                    return await controller.fetchFullCellValue(
                        tabId: "table:\(state.id)",
                        rowIndex: idx,
                        column: col
                    )
                },
                onDismiss: { controller.isInspectorOpen = false }
            )
        case let .sql(state):
            let activeSet = state.lastReport?.resultSets.first { $0.resultSetIndex == state.activeResultSetIndex }
                ?? state.lastReport?.resultSets.first
            let rowIdx = state.selectedResultRowIndex
            let selectedRow: AppTypedRow? = if let set = activeSet, let idx = rowIdx, idx < set.rows.count {
                set.rows[idx]
            } else {
                nil
            }
            GenericRowInspectorView(
                rowNumber: rowIdx.map { UInt64($0 + 1) },
                columns: activeSet?.columns ?? [],
                row: selectedRow,
                onLoadFullValue: { _ in nil },
                onDismiss: { controller.isInspectorOpen = false }
            )
        case nil:
            GenericRowInspectorView(
                rowNumber: nil,
                columns: [],
                row: nil,
                onLoadFullValue: { _ in nil },
                onDismiss: { controller.isInspectorOpen = false }
            )
        }
    }
}

/// Convenience wrapper binding `GenericRowInspectorView` to M1 `WorkspaceStore` (demo/prototype path).
public struct RowInspectorView: View {
    @Bindable public var store: WorkspaceStore

    public init(store: WorkspaceStore) {
        self.store = store
    }

    public var body: some View {
        let rowIdx = store.selectedRowIndex
        let selectedRow: AppTypedRow? = if let idx = rowIdx, idx < store.rows.count {
            store.rows[idx]
        } else {
            nil
        }
        GenericRowInspectorView(
            rowNumber: rowIdx.map { UInt64($0 + 1) },
            columns: store.columns,
            row: selectedRow,
            loadedFullValues: store.loadedFullValues,
            rowCachePrefix: rowIdx.map(String.init) ?? "0",
            loadingFullCellKey: store.loadingFullCellKey,
            onLoadFullValue: { column in
                guard let idx = rowIdx else { return nil }
                return await store.loadFullValueIfNeeded(rowIndex: idx, column: column)
            },
            onDismiss: {
                store.dismissTopLayer()
            }
        )
        .frame(width: SemanticTokens.defaultInspectorWidth)
    }
}
