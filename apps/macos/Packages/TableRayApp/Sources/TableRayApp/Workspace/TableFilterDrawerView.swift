import SwiftUI

/// Mutable draft row representing one parameterized AND filter condition in `TableFilterDrawerView`.
public struct FilterDraftRow: Identifiable, Equatable {
    public let id: UUID
    public var columnName: String
    public var filterOp: AppFilterOperator
    public var valueText: String

    public init(
        id: UUID = UUID(),
        columnName: String = "",
        filterOp: AppFilterOperator = .equal,
        valueText: String = ""
    ) {
        self.id = id
        self.columnName = columnName
        self.filterOp = filterOp
        self.valueText = valueText
    }

    public func toAppFilterCondition() -> AppFilterCondition? {
        guard !columnName.isEmpty else { return nil }
        let value: AppTypedValue? = if !filterOp.requiresValue {
            nil
        } else if let intVal = Int64(valueText) {
            .int64(intVal)
        } else {
            .text(valueText)
        }
        return AppFilterCondition(columnName: columnName, filterOp: filterOp, value: value)
    }

    public static func from(_ condition: AppFilterCondition) -> FilterDraftRow {
        let text: String = if let val = condition.value {
            LosslessClipboardFormatter.rawCopyString(for: val)
        } else {
            ""
        }
        return FilterDraftRow(
            id: condition.id,
            columnName: condition.columnName,
            filterOp: condition.filterOp,
            valueText: text
        )
    }
}

/// On-demand collapsible multi-condition parameterized filter drawer (`⌘F`, `docs/workspace-ui-redesign.md §4.5.1`).
public struct TableFilterDrawerView: View {
    public let columns: [AppColumnMeta]
    @Binding public var rows: [FilterDraftRow]
    public let onApply: () -> Void
    public let onClear: () -> Void
    public let onClose: () -> Void

    public init(
        columns: [AppColumnMeta],
        rows: Binding<[FilterDraftRow]>,
        onApply: @escaping () -> Void,
        onClear: @escaping () -> Void,
        onClose: @escaping () -> Void
    ) {
        self.columns = columns
        _rows = rows
        self.onApply = onApply
        self.onClear = onClear
        self.onClose = onClose
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach($rows) { $row in
                filterRowView(row: $row)
            }
            actionRow
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 8)
        .background(SemanticTokens.underPageBackground)
    }

    private func filterRowView(row: Binding<FilterDraftRow>) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Picker("列", selection: row.columnName) {
                Text("选择列…").tag("")
                ForEach(columns) { col in
                    Text(verbatim: col.name).tag(col.name)
                }
            }
            .labelsHidden()
            .frame(width: 160)
            .controlSize(.small)

            Picker("条件", selection: row.filterOp) {
                ForEach(AppFilterOperator.allCases) { opItem in
                    Text(opItem.rawValue).tag(opItem)
                }
            }
            .labelsHidden()
            .frame(width: 100)
            .controlSize(.small)

            if row.wrappedValue.filterOp.requiresValue {
                TextField("参数化筛选值…", text: row.valueText)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12, design: .monospaced))
                    .controlSize(.small)
                    .onSubmit(onApply)
            } else {
                Spacer()
            }

            if rows.count > 1 {
                Button {
                    rows.removeAll { $0.id == row.wrappedValue.id }
                } label: {
                    Image(systemName: "minus.circle")
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
                .buttonStyle(.plain)
                .help("移除此筛选条件")
            }
        }
    }

    private var actionRow: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Button {
                let defaultCol = columns.first?.name ?? ""
                rows.append(FilterDraftRow(columnName: defaultCol))
            } label: {
                Label("添加条件 (AND)", systemImage: "plus")
            }
            .controlSize(.small)

            Spacer()

            Button("清空", action: onClear)
                .controlSize(.small)

            Button("应用筛选", action: onApply)
                .buttonStyle(.borderedProminent)
                .controlSize(.small)

            Button(action: onClose) {
                Image(systemName: "xmark")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .help("收起筛选栏")
        }
    }
}
