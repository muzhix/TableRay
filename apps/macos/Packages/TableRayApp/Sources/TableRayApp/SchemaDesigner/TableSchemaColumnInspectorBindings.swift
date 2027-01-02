import SwiftUI

/// Bindings and charset/collation picker helpers extracted from `TableSchemaColumnInspectorForm`.
extension TableSchemaColumnInspectorForm {
    static let inheritTag = "__INHERIT__"

    @ViewBuilder
    func charsetOverrideSection(
        supportsCharset: Bool,
        editable: Bool,
        currentCharset: String?,
        currentCollation: String?,
        onUpdate: @escaping (String?, String?) -> Void
    ) -> some View {
        if !supportsCharset {
            Text(snapshot.engineKind == .mysql ? "非字符串类型无字符集与排序规则属性。" : "非字符串类型不支持 COLLATE。")
                .font(.system(size: 10.5))
                .foregroundStyle(SemanticTokens.tertiaryText)
        } else if snapshot.engineKind == .mysql {
            mysqlCharsetPickers(
                editable: editable,
                currentCharset: currentCharset,
                currentCollation: currentCollation,
                onUpdate: onUpdate
            )
        } else {
            postgresCollationPicker(
                editable: editable,
                currentCollation: currentCollation,
                onUpdate: onUpdate
            )
        }
    }

    private func mysqlCharsetPickers(
        editable: Bool,
        currentCharset: String?,
        currentCollation: String?,
        onUpdate: @escaping (String?, String?) -> Void
    ) -> some View {
        let inherited = SchemaCharsetCatalog.isColumnCharsetInherited(
            colCharset: currentCharset,
            colCollation: currentCollation,
            tableMeta: snapshot.tableMeta
        )
        let tblCs = SchemaCharsetCatalog.tableDefaultCharset(from: snapshot.tableMeta) ?? "utf8mb4"
        let tblCo = SchemaCharsetCatalog.tableDefaultCollation(from: snapshot.tableMeta) ?? ""
        let activeCs = inherited ? tblCs : (currentCharset ?? tblCs)
        let collations = SchemaCharsetCatalog.mysqlCollations(forCharset: activeCs, including: currentCollation)
        let charsets = SchemaCharsetCatalog.mergedOptions(SchemaCharsetCatalog.mysqlCharsets, including: currentCharset)

        return VStack(alignment: .leading, spacing: 6) {
            fieldRow("字符集（列级覆写）") {
                Picker(
                    "",
                    selection: mysqlCharsetBinding(
                        inherited: inherited,
                        current: currentCharset,
                        fallback: tblCs,
                        onUpdate: onUpdate
                    )
                ) {
                    Text("继承表默认 (\(tblCs))").tag(Self.inheritTag)
                    Divider()
                    ForEach(charsets, id: \.self) { Text($0).tag($0) }
                }
                .labelsHidden()
                .disabled(!editable)
            }
            fieldRow("排序规则（列级覆写）") {
                Picker(
                    "",
                    selection: mysqlCollationBinding(
                        inherited: inherited,
                        activeCharset: activeCs,
                        current: currentCollation ?? collations.first,
                        onUpdate: onUpdate
                    )
                ) {
                    Text(tblCo.isEmpty ? "继承表默认" : "继承表默认 (\(tblCo))").tag(Self.inheritTag)
                    if !inherited {
                        Divider()
                        ForEach(collations, id: \.self) { Text($0).tag($0) }
                    }
                }
                .labelsHidden()
                .disabled(!editable || inherited)
            }
        }
    }

    private func mysqlCharsetBinding(
        inherited: Bool,
        current: String?,
        fallback: String,
        onUpdate: @escaping (String?, String?) -> Void
    ) -> Binding<String> {
        Binding(
            get: { inherited ? Self.inheritTag : (current ?? fallback) },
            set: { picked in
                if picked == Self.inheritTag {
                    onUpdate(nil, nil)
                } else {
                    onUpdate(picked, SchemaCharsetCatalog.mysqlDefaultCollation(forCharset: picked))
                }
            }
        )
    }

    private func mysqlCollationBinding(
        inherited: Bool,
        activeCharset: String,
        current: String?,
        onUpdate: @escaping (String?, String?) -> Void
    ) -> Binding<String> {
        Binding(
            get: { inherited ? Self.inheritTag : (current ?? Self.inheritTag) },
            set: { picked in
                if picked == Self.inheritTag {
                    onUpdate(nil, nil)
                } else {
                    onUpdate(activeCharset, picked)
                }
            }
        )
    }

    private func postgresCollationPicker(
        editable: Bool,
        currentCollation: String?,
        onUpdate: @escaping (String?, String?) -> Void
    ) -> some View {
        let options = SchemaCharsetCatalog.mergedOptions(
            SchemaCharsetCatalog.postgresCollations,
            including: currentCollation
        )
        let binding = Binding<String>(
            get: { (currentCollation?.isEmpty == false) ? (currentCollation ?? Self.inheritTag) : Self.inheritTag },
            set: { picked in onUpdate(nil, picked == Self.inheritTag ? nil : picked) }
        )
        return fieldRow("排序规则 (COLLATE)") {
            Picker("", selection: binding) {
                Text("继承数据库默认").tag(Self.inheritTag)
                Divider()
                ForEach(options, id: \.self) { Text($0).tag($0) }
            }
            .labelsHidden()
            .disabled(!editable)
        }
    }

    func existingCharset(col: AppColumnSchemaSpec, alter: AppDraftAlterColumn?) -> String? {
        if let alter { return alter.charset }
        if case let .mysql(charset, _, _, _, _, _, _) = col.dialectMeta { return charset }
        return nil
    }

    func existingCollation(col: AppColumnSchemaSpec, alter: AppDraftAlterColumn?) -> String? {
        if let alter { return alter.collation }
        switch col.dialectMeta {
        case let .mysql(_, collation, _, _, _, _, _): return collation
        case let .postgres(collation, _, _, _): return collation
        case .generic: return nil
        }
    }

    func existingNameBinding(col: AppColumnSchemaSpec, alter: AppDraftAlterColumn?) -> Binding<String> {
        Binding(
            get: { alter?.newName ?? col.name },
            set: { val in
                let trimmed = val.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !trimmed.isEmpty else { return }
                onMutateDraft { SchemaDraftHelpers.applyColumnAlter(in: &$0, original: col) { $0.newName = trimmed } }
            }
        )
    }

    func existingDataTypeBinding(col: AppColumnSchemaSpec, alter: AppDraftAlterColumn?) -> Binding<String> {
        Binding(
            get: { alter?.dataType ?? col.dataType },
            set: { val in
                let trimmed = val.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !trimmed.isEmpty else { return }
                onMutateDraft { SchemaDraftHelpers.applyColumnAlter(in: &$0, original: col) { $0.dataType = trimmed } }
            }
        )
    }

    func existingNotNullBinding(col: AppColumnSchemaSpec, alter: AppDraftAlterColumn?) -> Binding<Bool> {
        Binding(
            get: { col.isPrimaryKey || !(alter?.nullable ?? col.nullable) },
            set: { notNull in
                guard !col.isPrimaryKey else { return }
                onMutateDraft { SchemaDraftHelpers.applyColumnAlter(in: &$0, original: col) { $0.nullable = !notNull } }
            }
        )
    }

    func existingDefaultBinding(col: AppColumnSchemaSpec, alter: AppDraftAlterColumn?) -> Binding<String> {
        let dialect = snapshot.engineKind
        return Binding(
            get: { SchemaDraftHelpers.editableDefaultText(for: alter?.defaultValue ?? col.defaultValue) },
            set: { raw in
                let parsed = SchemaDraftHelpers.parseDefaultValue(raw, dialect: dialect)
                onMutateDraft {
                    SchemaDraftHelpers.applyColumnAlter(in: &$0, original: col) { $0.defaultValue = parsed }
                }
            }
        )
    }

    func existingCommentBinding(col: AppColumnSchemaSpec, alter: AppDraftAlterColumn?) -> Binding<String> {
        Binding(
            get: { alter?.comment ?? col.comment ?? "" },
            set: { raw in
                onMutateDraft {
                    SchemaDraftHelpers.applyColumnAlter(in: &$0, original: col) { $0.comment = raw.isEmpty ? nil : raw }
                }
            }
        )
    }

    func addedBinding(
        _ id: UUID,
        get: @escaping (AppDraftAddColumn) -> String,
        set: @escaping (inout AppDraftAddColumn, String) -> Void
    ) -> Binding<String> {
        Binding(
            get: { draft.addColumns.first { $0.id == id }.map(get) ?? "" },
            set: { val in
                onMutateDraft { draft in
                    guard let idx = draft.addColumns.firstIndex(where: { $0.id == id }) else { return }
                    set(&draft.addColumns[idx], val)
                }
            }
        )
    }

    func addedNotNullBinding(_ addCol: AppDraftAddColumn) -> Binding<Bool> {
        Binding(
            get: { !(draft.addColumns.first { $0.id == addCol.id }?.nullable ?? addCol.nullable) },
            set: { notNull in
                onMutateDraft { draft in
                    guard let idx = draft.addColumns.firstIndex(where: { $0.id == addCol.id }) else { return }
                    draft.addColumns[idx].nullable = !notNull
                }
            }
        )
    }

    func addedAutoIncBinding(_ addCol: AppDraftAddColumn) -> Binding<Bool> {
        Binding(
            get: { draft.addColumns.first { $0.id == addCol.id }?.autoIncrementOrIdentity ?? false },
            set: { enabled in
                onMutateDraft { draft in
                    guard let idx = draft.addColumns.firstIndex(where: { $0.id == addCol.id }) else { return }
                    draft.addColumns[idx].autoIncrementOrIdentity = enabled
                    if enabled { draft.addColumns[idx].nullable = false }
                }
            }
        )
    }

    func addedDefaultBinding(_ addCol: AppDraftAddColumn) -> Binding<String> {
        let dialect = snapshot.engineKind
        return Binding(
            get: {
                let def = draft.addColumns.first { $0.id == addCol.id }?.defaultValue ?? addCol.defaultValue
                return SchemaDraftHelpers.editableDefaultText(for: def)
            },
            set: { raw in
                let parsed = SchemaDraftHelpers.parseDefaultValue(raw, dialect: dialect)
                onMutateDraft { draft in
                    guard let idx = draft.addColumns.firstIndex(where: { $0.id == addCol.id }) else { return }
                    draft.addColumns[idx].defaultValue = parsed
                }
            }
        )
    }

    func addedCommentBinding(_ addCol: AppDraftAddColumn) -> Binding<String> {
        Binding(
            get: { draft.addColumns.first { $0.id == addCol.id }?.comment ?? "" },
            set: { raw in
                onMutateDraft { draft in
                    guard let idx = draft.addColumns.firstIndex(where: { $0.id == addCol.id }) else { return }
                    draft.addColumns[idx].comment = raw.isEmpty ? nil : raw
                }
            }
        )
    }
}
