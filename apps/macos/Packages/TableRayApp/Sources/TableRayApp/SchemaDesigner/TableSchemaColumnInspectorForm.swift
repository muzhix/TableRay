import SwiftUI

/// Editable column-properties section hosted inside `TableSchemaInspectorView`,
/// providing column detail editing including independent character set & collation
/// override dropdowns for string columns (`docs/structure-grid-and-table-properties-design.md §5.2, §5.3`).
struct TableSchemaColumnInspectorForm: View {
    let snapshot: AppTableSchemaSnapshot
    let draft: TableSchemaDraftState
    let existingColumn: AppColumnSchemaSpec?
    let addedColumn: AppDraftAddColumn?
    let canEdit: Bool
    let onMutateDraft: ((inout TableSchemaDraftState) -> Void) -> Void

    var body: some View {
        if let col = existingColumn {
            existingColumnForm(col)
        } else if let addCol = addedColumn {
            addedColumnForm(addCol)
        }
    }

    private func existingColumnForm(_ col: AppColumnSchemaSpec) -> some View {
        let alter = draft.alterColumns.first { $0.originalName == col.name }
        let isDropped = draft.dropColumns.contains(col.name)
        let editable = canEdit && !isDropped
        let supportsCharset = SchemaCharsetCatalog.supportsCharsetOrCollation(
            dataType: alter?.dataType ?? col.dataType,
            dialect: snapshot.engineKind
        )

        return VStack(alignment: .leading, spacing: 8) {
            sectionHeader("列属性", badge: isDropped ? "待删除" : (alter != nil ? "已修改" : nil))
            existingCoreFields(col: col, alter: alter, editable: editable)
            charsetOverrideSection(
                supportsCharset: supportsCharset,
                editable: editable,
                currentCharset: existingCharset(col: col, alter: alter),
                currentCollation: existingCollation(col: col, alter: alter),
                onUpdate: { newCs, newCo in
                    onMutateDraft { draft in
                        SchemaDraftHelpers.applyColumnAlter(in: &draft, original: col) { item in
                            item.charset = newCs
                            item.collation = newCo
                        }
                    }
                }
            )
            existingReadonlyExtraRows(col)
        }
    }

    private func existingCoreFields(
        col: AppColumnSchemaSpec,
        alter: AppDraftAlterColumn?,
        editable: Bool
    ) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            fieldRow("列名") {
                TextField("列名", text: existingNameBinding(col: col, alter: alter))
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 11.5, design: .monospaced))
                    .disabled(!editable)
            }
            fieldRow("数据类型") {
                TextField("数据类型", text: existingDataTypeBinding(col: col, alter: alter))
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 11.5, design: .monospaced))
                    .disabled(!editable)
            }
            Toggle("非空 (NOT NULL)", isOn: existingNotNullBinding(col: col, alter: alter))
                .toggleStyle(.checkbox)
                .font(.system(size: 11.5))
                .disabled(!editable || col.isPrimaryKey)
            fieldRow("默认值") {
                TextField("空=无默认, NULL, 字面量或表达式", text: existingDefaultBinding(col: col, alter: alter))
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 11.5, design: .monospaced))
                    .disabled(!editable)
            }
            fieldRow("注释") {
                TextField("列注释", text: existingCommentBinding(col: col, alter: alter), axis: .vertical)
                    .textFieldStyle(.roundedBorder)
                    .lineLimit(2 ... 4)
                    .font(.system(size: 11.5))
                    .disabled(!editable)
            }
        }
    }

    private func addedColumnForm(_ addCol: AppDraftAddColumn) -> some View {
        let supportsCharset = SchemaCharsetCatalog.supportsCharsetOrCollation(
            dataType: addCol.dataType,
            dialect: snapshot.engineKind
        )
        return VStack(alignment: .leading, spacing: 8) {
            sectionHeader("新增列属性", badge: "新增")
            addedCoreFields(addCol)
            charsetOverrideSection(
                supportsCharset: supportsCharset,
                editable: canEdit,
                currentCharset: addCol.charset,
                currentCollation: addCol.collation,
                onUpdate: { newCs, newCo in
                    onMutateDraft { draft in
                        guard let idx = draft.addColumns.firstIndex(where: { $0.id == addCol.id }) else { return }
                        draft.addColumns[idx].charset = newCs
                        draft.addColumns[idx].collation = newCo
                    }
                }
            )
        }
    }

    private func addedCoreFields(_ addCol: AppDraftAddColumn) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            fieldRow("列名") {
                TextField("输入列名…", text: addedBinding(addCol.id, get: \.name, set: { $0.name = $1 }))
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 11.5, design: .monospaced))
                    .disabled(!canEdit)
            }
            fieldRow("数据类型") {
                TextField("数据类型", text: addedBinding(addCol.id, get: \.dataType, set: { $0.dataType = $1 }))
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 11.5, design: .monospaced))
                    .disabled(!canEdit)
            }
            Toggle("非空 (NOT NULL)", isOn: addedNotNullBinding(addCol))
                .toggleStyle(.checkbox)
                .font(.system(size: 11.5))
                .disabled(!canEdit)
            Toggle(
                snapshot.engineKind == .mysql ? "自动递增 (AUTO_INCREMENT)" : "自增标识 (IDENTITY)",
                isOn: addedAutoIncBinding(addCol)
            )
            .toggleStyle(.checkbox)
            .font(.system(size: 11.5))
            .disabled(!canEdit)
            fieldRow("默认值") {
                TextField("空=无默认, NULL, 字面量或表达式", text: addedDefaultBinding(addCol))
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 11.5, design: .monospaced))
                    .disabled(!canEdit)
            }
            fieldRow("注释") {
                TextField("列注释", text: addedCommentBinding(addCol), axis: .vertical)
                    .textFieldStyle(.roundedBorder)
                    .lineLimit(2 ... 4)
                    .font(.system(size: 11.5))
                    .disabled(!canEdit)
            }
        }
    }

    @ViewBuilder
    private func existingReadonlyExtraRows(_ col: AppColumnSchemaSpec) -> some View {
        if !col.extraDisplay.isEmpty {
            readonlyRow("附加属性", col.extraDisplay)
        }
        if case let .mysql(_, _, _, _, genExpr?, _, _) = col.dialectMeta {
            readonlyRow("生成表达式", genExpr)
        } else if case let .postgres(_, _, genExpr, storage) = col.dialectMeta {
            if let genExpr { readonlyRow("生成表达式", genExpr) }
            if let storage { readonlyRow("存储策略", storage) }
        }
    }

    func sectionHeader(_ title: String, badge: String?) -> some View {
        HStack(spacing: 6) {
            Text(title)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(SemanticTokens.secondaryText)
            if let badge {
                Text(badge)
                    .font(.system(size: 9.5, weight: .semibold))
                    .foregroundStyle(SemanticTokens.environmentDev)
                    .padding(.horizontal, 5)
                    .padding(.vertical, 1)
                    .background(SemanticTokens.environmentDev.opacity(0.14), in: Capsule())
            }
            Spacer()
        }
    }

    func fieldRow(_ label: String, @ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label)
                .font(.system(size: 10))
                .foregroundStyle(SemanticTokens.tertiaryText)
            content()
        }
    }

    func readonlyRow(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(label)
                .font(.system(size: 10))
                .foregroundStyle(SemanticTokens.tertiaryText)
            Text(verbatim: value)
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
                .textSelection(.enabled)
        }
    }
}
