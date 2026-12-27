import SwiftUI

/// Explicit cell editor modal/popover supporting lossless raw text, `NULL`, `""` (empty string),
/// and `DEFAULT` (insert rows only) without ever editing truncated `Unloaded` previews.
public struct CellEditSheet: View {
    public let columnInfo: AppColumnEditInfo
    public let isInsertRow: Bool
    public let initialValue: AppTypedValue
    public let onCancel: () -> Void
    public let onSave: (AppTypedValue) -> Void

    @State private var textInput: String
    @State private var selectedSentinel: SentinelChoice

    private enum SentinelChoice: Equatable {
        case textValue
        case nullValue
        case emptyStringValue
        case dbDefaultValue
    }

    public init(
        columnInfo: AppColumnEditInfo,
        isInsertRow: Bool,
        initialValue: AppTypedValue,
        onCancel: @escaping () -> Void,
        onSave: @escaping (AppTypedValue) -> Void
    ) {
        self.columnInfo = columnInfo
        self.isInsertRow = isInsertRow
        self.initialValue = initialValue
        self.onCancel = onCancel
        self.onSave = onSave

        switch initialValue {
        case .null:
            _textInput = State(initialValue: "")
            _selectedSentinel = State(initialValue: .nullValue)
        case .emptyString:
            _textInput = State(initialValue: "")
            _selectedSentinel = State(initialValue: .emptyStringValue)
        case .dbDefault:
            _textInput = State(initialValue: "")
            _selectedSentinel = State(initialValue: .dbDefaultValue)
        default:
            _textInput = State(initialValue: TypedValueFormatter.exactRawString(for: initialValue))
            _selectedSentinel = State(initialValue: .textValue)
        }
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: columnInfo.meta.name)
                        .font(.headline.monospaced())
                    Text(verbatim: "\(columnInfo.meta.dialectType) · \(columnInfo.meta.nullable ? "可空" : "非空")")
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
                Spacer()
                sentinelButtons
            }

            if case let .nullOnlyWhenNullable(reason) = columnInfo.editMode {
                HStack(spacing: 6) {
                    Image(systemName: "info.circle.fill")
                        .foregroundStyle(SemanticTokens.warningAccent)
                    Text(reason)
                        .font(.caption)
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 6))
            }

            if selectedSentinel == .textValue {
                TextEditor(text: $textInput)
                    .font(.system(size: 12.5, design: .monospaced))
                    .frame(minHeight: 140, maxHeight: 260)
                    .padding(6)
                    .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 6))
                    .overlay(
                        RoundedRectangle(cornerRadius: 6)
                            .strokeBorder(SemanticTokens.separator, lineWidth: 0.75)
                    )
                    .disabled(!canEditText)
            } else {
                sentinelBanner
            }

            HStack {
                Text("仅暂存至本地编辑草稿，不会立即写入数据库")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Spacer()
                Button("取消", role: .cancel, action: onCancel)
                    .keyboardShortcut(.cancelAction)
                Button("暂存修改") {
                    onSave(resolvedValue())
                }
                .buttonStyle(.borderedProminent)
                .disabled(!canCommitDraft)
            }
        }
        .padding(SemanticTokens.spacingLG)
        .frame(width: 500)
    }

    private var canEditText: Bool {
        if isInsertRow, columnInfo.isPrimaryKey, !columnInfo.isGenerated {
            return true
        }
        return columnInfo.editMode.allowsInlineTextEdit
    }

    private var canCommitDraft: Bool {
        switch selectedSentinel {
        case .nullValue:
            columnInfo.meta.nullable && (columnInfo.editMode.allowsSettingNull || isInsertRow)
        case .dbDefaultValue:
            isInsertRow
        case .emptyStringValue, .textValue:
            canEditText
        }
    }

    private var sentinelButtons: some View {
        HStack(spacing: 6) {
            if canEditText {
                Button("文本") { selectedSentinel = .textValue }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                Button("空串 \"\"") { selectedSentinel = .emptyStringValue }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
            }
            if columnInfo.meta.nullable {
                Button("NULL") { selectedSentinel = .nullValue }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
            }
            if isInsertRow {
                Button("DEFAULT") { selectedSentinel = .dbDefaultValue }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
            }
        }
    }

    private var sentinelBanner: some View {
        let title = switch selectedSentinel {
        case .nullValue: "将写入 SQL NULL"
        case .emptyStringValue: "将写入空字符串 \"\"（0 字符，严格区分于 NULL）"
        case .dbDefaultValue: "新增行将使用数据库默认值（DEFAULT）"
        case .textValue: ""
        }
        return Text(title)
            .font(.callout.monospaced())
            .foregroundStyle(SemanticTokens.secondaryText)
            .frame(maxWidth: .infinity, minHeight: 80)
            .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 6))
    }

    private func resolvedValue() -> AppTypedValue {
        switch selectedSentinel {
        case .nullValue: .null
        case .emptyStringValue: .emptyString
        case .dbDefaultValue: .dbDefault
        case .textValue: TablePasteAnalyzer.parseInputText(textInput, for: columnInfo)
        }
    }
}
