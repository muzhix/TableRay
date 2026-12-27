import AppKit
import SwiftUI

/// Right-hand Row Inspector (320 pt default collapsed, non-focus-stealing, DESIGN.md §4.1).
public struct RowInspectorView: View {
    @Bindable public var store: WorkspaceStore

    public init(store: WorkspaceStore) {
        self.store = store
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            headerBar
            Divider()
            searchBar
            Divider()
            fieldList
        }
        .frame(width: SemanticTokens.defaultInspectorWidth)
        .background(SemanticTokens.windowBackground)
    }

    private var headerBar: some View {
        HStack {
            Text("整行检查器")
                .font(.headline)
            Spacer()
            if let rowIdx = store.selectedRowIndex {
                Text("第 \(rowIdx + 1) 行")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
            Button {
                store.dismissTopLayer()
            } label: {
                Image(systemName: "xmark")
            }
            .buttonStyle(.plain)
            .help("关闭检查器 (Esc)")
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, SemanticTokens.spacingSM)
    }

    private var searchBar: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(SemanticTokens.secondaryText)
            TextField("过滤检查器字段…", text: $store.inspectorSearchText)
                .textFieldStyle(.plain)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
    }

    private var fieldList: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
                if let rowIdx = store.selectedRowIndex, rowIdx < store.rows.count {
                    let row = store.rows[rowIdx]
                    ForEach(filteredColumns) { column in
                        fieldCard(rowIdx: rowIdx, row: row, column: column)
                    }
                } else {
                    Text("请在数据网格中选中一行")
                        .font(.callout)
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .padding(SemanticTokens.spacingMD)
                }
            }
            .padding(SemanticTokens.spacingMD)
        }
    }

    private var filteredColumns: [AppColumnMeta] {
        let query = store.inspectorSearchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !query.isEmpty else { return store.columns }
        return store.columns.filter { $0.name.lowercased().contains(query) }
    }

    private func fieldCard(rowIdx: Int, row: AppTypedRow, column: AppColumnMeta) -> some View {
        let colIdx = Int(column.ordinal)
        let baseValue = colIdx < row.values.count ? row.values[colIdx] : .null
        let cacheKey = store.cellCacheKey(rowIndex: rowIdx, columnOrdinal: column.ordinal)
        let resolvedValue = store.loadedFullValues[cacheKey] ?? baseValue
        let isLoading = store.loadingFullCellKey == cacheKey

        return VStack(alignment: .leading, spacing: SemanticTokens.spacingXS) {
            HStack {
                Text(column.name)
                    .font(.caption.weight(.semibold))
                Text(column.dialectType)
                    .font(.caption2.monospaced())
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Spacer()
                Button("复制原值") {
                    Task {
                        let valueToCopy = await store.loadFullValueIfNeeded(rowIndex: rowIdx, column: column)
                            ?? resolvedValue
                        copyToPasteboard(TypedValueFormatter.exactRawString(for: valueToCopy))
                    }
                }
                .buttonStyle(.borderless)
                .font(.caption)
            }

            fieldBody(
                rowIdx: rowIdx,
                column: column,
                resolvedValue: resolvedValue,
                isLoading: isLoading
            )
        }
        .padding(SemanticTokens.spacingSM)
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 6))
    }

    @ViewBuilder
    private func fieldBody(
        rowIdx: Int,
        column: AppColumnMeta,
        resolvedValue: AppTypedValue,
        isLoading: Bool
    ) -> some View {
        if case let .unloaded(byteLen, preview) = resolvedValue {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingXS) {
                Text(preview ?? "超长字段未加载")
                    .font(SemanticTokens.monoFont)
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(3)
                Button(isLoading ? "加载中…" : "加载完整值 (\(TypedValueFormatter.formatBytes(byteLen)))") {
                    Task {
                        _ = await store.loadFullValueIfNeeded(rowIndex: rowIdx, column: column)
                    }
                }
                .disabled(isLoading)
                .controlSize(.small)
            }
        } else if resolvedValue == .emptyString {
            Text("空字符串 (0 字符)")
                .font(.caption.italic())
                .foregroundStyle(SemanticTokens.tertiaryText)
        } else {
            Text(inspectorDisplayText(for: resolvedValue))
                .font(SemanticTokens.monoFont)
                .textSelection(.enabled)
                .lineLimit(14)
        }
    }

    private func inspectorDisplayText(for value: AppTypedValue) -> String {
        let raw = TypedValueFormatter.exactRawString(for: value)
        // Truncate inline SwiftUI Text render at 16 KiB so 8 MiB payloads never stall layout,
        // while Copy always puts the 100% lossless full value on the pasteboard.
        if raw.count > 16384 {
            let prefix = raw.prefix(16384)
            return "\(prefix)\n…（已加载完整值共 \(raw.count.formatted()) 字符，点击「复制原值」获取全部内容）"
        }
        return raw
    }

    private func copyToPasteboard(_ text: String) {
        let board = NSPasteboard.general
        board.clearContents()
        board.setString(text, forType: .string)
    }
}
