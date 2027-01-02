import SwiftUI

/// Structured multi-column index picker popover anchored beneath an index grid cell,
/// supporting column selection, ordering, `ASC/DESC` toggle, MySQL prefix lengths,
/// and automatic index name suggestion.
struct IndexColumnsPickerPopover: View {
    let dialect: AppEngineKind
    let tableName: String
    let availableColumns: [String]
    let initialKeyParts: [AppDraftIndexKeyPart]
    let initialIndexName: String
    let isUnique: Bool
    let onCommit: ([AppDraftIndexKeyPart], String) -> Void
    let onCancel: () -> Void

    @State private var keyParts: [AppDraftIndexKeyPart]
    @State private var indexName: String

    init(
        dialect: AppEngineKind,
        tableName: String,
        availableColumns: [String],
        initialKeyParts: [AppDraftIndexKeyPart],
        initialIndexName: String,
        isUnique: Bool,
        onCommit: @escaping ([AppDraftIndexKeyPart], String) -> Void,
        onCancel: @escaping () -> Void
    ) {
        self.dialect = dialect
        self.tableName = tableName
        self.availableColumns = availableColumns
        self.initialKeyParts = initialKeyParts
        self.initialIndexName = initialIndexName
        self.isUnique = isUnique
        self.onCommit = onCommit
        self.onCancel = onCancel
        _keyParts = State(initialValue: initialKeyParts)
        _indexName = State(initialValue: initialIndexName)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("选择索引列与顺序")
                .font(.system(size: 12, weight: .semibold))

            if !keyParts.isEmpty {
                selectedKeyPartsSection
                Divider()
            }

            columnChecklistSection

            Divider()

            HStack {
                Text(verbatim: "已选 \(keyParts.count) 列")
                    .font(.system(size: 10.5))
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Spacer()
                Button("取消", action: onCancel)
                    .controlSize(.small)
                Button("确定") {
                    onCommit(keyParts, indexName)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .disabled(keyParts.isEmpty)
            }
        }
        .padding(12)
        .frame(width: 320)
    }

    private var columnChecklistSection: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(availableColumns, id: \.self) { colName in
                    let isSelected = keyParts.contains { $0.columnName == colName }
                    Button {
                        if isSelected {
                            keyParts.removeAll { $0.columnName == colName }
                        } else {
                            keyParts.append(AppDraftIndexKeyPart(columnName: colName))
                            suggestIndexNameIfAuto()
                        }
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: isSelected ? "checkmark.square.fill" : "square")
                                .foregroundStyle(
                                    isSelected ? SemanticTokens.environmentDev : SemanticTokens.tertiaryText
                                )
                            Text(verbatim: colName)
                                .font(.system(size: 11.5, design: .monospaced))
                                .foregroundStyle(SemanticTokens.primaryText)
                            Spacer()
                        }
                        .padding(.vertical, 2)
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .frame(maxHeight: 160)
    }

    private var selectedKeyPartsSection: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("已选列（按索引键顺序）")
                .font(.system(size: 10.5))
                .foregroundStyle(SemanticTokens.secondaryText)
            ForEach(Array(keyParts.enumerated()), id: \.element.id) { idx, part in
                HStack(spacing: 6) {
                    Text(verbatim: "\(idx + 1). \(part.columnName)")
                        .font(.system(size: 11.5, design: .monospaced))
                        .frame(minWidth: 100, alignment: .leading)
                    Button(part.direction.rawValue) {
                        keyParts[idx].direction = part.direction == .asc ? .desc : .asc
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.mini)

                    if dialect == .mysql {
                        TextField(
                            "前缀",
                            text: Binding(
                                get: { part.prefixLength.map(String.init) ?? "" },
                                set: { keyParts[idx].prefixLength = UInt32($0) }
                            )
                        )
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 10.5, design: .monospaced))
                        .frame(width: 44)
                    }

                    Button {
                        guard idx > 0 else { return }
                        keyParts.swapAt(idx, idx - 1)
                    } label: {
                        Image(systemName: "arrow.up")
                    }
                    .buttonStyle(.plain)
                    .disabled(idx == 0)

                    Button {
                        guard idx + 1 < keyParts.count else { return }
                        keyParts.swapAt(idx, idx + 1)
                    } label: {
                        Image(systemName: "arrow.down")
                    }
                    .buttonStyle(.plain)
                    .disabled(idx + 1 == keyParts.count)

                    Button {
                        keyParts.remove(at: idx)
                    } label: {
                        Image(systemName: "xmark")
                            .foregroundStyle(SemanticTokens.dangerAccent)
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private func suggestIndexNameIfAuto() {
        let trimmed = indexName.trimmingCharacters(in: .whitespaces)
        let isAutoName = trimmed.isEmpty
            || trimmed.hasPrefix("idx_\(tableName)_")
            || trimmed.hasPrefix("uk_\(tableName)_")
        if isAutoName {
            let prefix = isUnique ? "uk" : "idx"
            let cols = keyParts.map(\.columnName).joined(separator: "_")
            if !cols.isEmpty {
                indexName = "\(prefix)_\(tableName)_\(cols)"
            }
        }
    }
}
