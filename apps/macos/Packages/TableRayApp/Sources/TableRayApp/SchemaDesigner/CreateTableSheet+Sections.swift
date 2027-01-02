import AppKit
import SwiftUI

/// Sub-sections and column editor rows extracted from `CreateTableSheet` (`M4-08`).
extension CreateTableSheet {
    var tableMetaSection: some View {
        let engines = SchemaCharsetCatalog.mergedOptions(SchemaCharsetCatalog.mysqlEngines, including: engine)
        let charsets = SchemaCharsetCatalog.mergedOptions(SchemaCharsetCatalog.mysqlCharsets, including: charset)
        let collations = SchemaCharsetCatalog.mysqlCollations(forCharset: charset, including: collation)

        return AppFormGroupCard(title: "表基本信息") {
            AppFormRow("表名", labelWidth: 68, isRequired: true) {
                TextField("例如：audit_events", text: $tableName)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12, design: .monospaced))
                    .frame(width: 220)

                Text("表注释")
                    .font(.system(size: 12))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .padding(.leading, 8)
                TextField("可选", text: $tableComment)
                    .textFieldStyle(.roundedBorder)
            }

            if engineKind == .mysql {
                AppFormRow("存储引擎", labelWidth: 68) {
                    Picker("存储引擎", selection: $engine) {
                        ForEach(engines, id: \.self) { Text($0).tag($0) }
                    }
                    .labelsHidden()
                    .frame(width: 110)

                    Text("字符集")
                        .font(.system(size: 12))
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .padding(.leading, 6)
                    Picker("字符集", selection: $charset) {
                        ForEach(charsets, id: \.self) { Text($0).tag($0) }
                    }
                    .labelsHidden()
                    .frame(width: 110)
                    .onChange(of: charset) { _, newCharset in
                        let valid = SchemaCharsetCatalog.mysqlCollations(forCharset: newCharset)
                        if !valid.contains(collation) {
                            collation = SchemaCharsetCatalog.mysqlDefaultCollation(forCharset: newCharset)
                        }
                    }

                    Text("排序规则")
                        .font(.system(size: 12))
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .padding(.leading, 6)
                    Picker("排序规则", selection: $collation) {
                        ForEach(collations, id: \.self) { Text($0).tag($0) }
                    }
                    .labelsHidden()
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }

    var columnsSection: some View {
        let autoLabel = engineKind == .mysql ? "自增" : "标识"
        return AppFormGroupCard(
            title: "列定义（\(columns.count) 列）",
            trailing: {
                Button {
                    columns.append(
                        AppDraftCreateColumn(
                            name: "col_\(columns.count + 1)",
                            dataType: engineKind == .mysql ? "varchar(64)" : "text"
                        )
                    )
                } label: {
                    Label("添加列", systemImage: "plus")
                }
                .controlSize(.small)
            },
            content: {
                VStack(spacing: 6) {
                    columnHeaderRow(autoLabel: autoLabel)
                    Divider().opacity(0.6)
                    ForEach($columns) { $col in
                        columnEditorRow($col, autoLabel: autoLabel)
                    }
                }
            }
        )
    }

    func columnHeaderRow(autoLabel: String) -> some View {
        HStack(spacing: 8) {
            Text("列名 *").frame(width: 132, alignment: .leading)
            Text("数据类型 *").frame(width: 146, alignment: .leading)
            Text("默认值").frame(width: 108, alignment: .leading)
            Text("PK").frame(width: 28, alignment: .center)
            Text(autoLabel).frame(width: 32, alignment: .center)
            Text("非空").frame(width: 32, alignment: .center)
            Text("注释").frame(maxWidth: .infinity, alignment: .leading)
            Spacer().frame(width: 22)
        }
        .font(.system(size: 11, weight: .semibold))
        .foregroundStyle(SemanticTokens.secondaryText)
    }

    func columnEditorRow(_ col: Binding<AppDraftCreateColumn>, autoLabel: String) -> some View {
        let defaultBinding = Binding<String>(
            get: { Self.formatDefaultInput(col.wrappedValue.defaultValue) },
            set: { col.wrappedValue.defaultValue = Self.parseDefaultInput($0) }
        )

        return HStack(spacing: 8) {
            TextField("列名", text: col.name)
                .textFieldStyle(.roundedBorder)
                .font(.system(size: 12, design: .monospaced))
                .frame(width: 132)

            columnTypeField(col)

            TextField("无", text: defaultBinding)
                .textFieldStyle(.roundedBorder)
                .font(.system(size: 11.5, design: .monospaced))
                .disabled(col.wrappedValue.autoIncrementOrIdentity)
                .frame(width: 108)
                .help("留空无默认值；输入 NULL 表示 DEFAULT NULL；输入 CURRENT_TIMESTAMP 或字面量")

            columnFlagToggles(col, autoLabel: autoLabel)

            TextField(
                "可选",
                text: Binding(
                    get: { col.wrappedValue.comment ?? "" },
                    set: { col.wrappedValue.comment = $0.isEmpty ? nil : $0 }
                )
            )
            .textFieldStyle(.roundedBorder)
            .font(.system(size: 12))

            Button {
                columns.removeAll { $0.id == col.wrappedValue.id }
            } label: {
                Image(systemName: "trash")
                    .font(.system(size: 11.5))
                    .foregroundStyle(
                        columns.count <= 1 ? SemanticTokens.tertiaryText : SemanticTokens.secondaryText
                    )
                    .frame(width: 22, height: 22)
            }
            .buttonStyle(.plain)
            .disabled(columns.count <= 1)
            .help("删除此列")
        }
    }

    private func columnTypeField(_ col: Binding<AppDraftCreateColumn>) -> some View {
        let presets = SchemaDataTypePresets.presets(for: engineKind)
        return HStack(spacing: 2) {
            TextField("类型", text: col.dataType)
                .textFieldStyle(.roundedBorder)
                .font(.system(size: 11.5, design: .monospaced))
            Menu {
                ForEach(presets, id: \.self) { preset in
                    Button(preset) { col.wrappedValue.dataType = preset }
                }
            } label: {
                Image(systemName: "chevron.up.chevron.down")
                    .font(.system(size: 9))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .frame(width: 18, height: 22)
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .help("选择常用数据类型")
        }
        .frame(width: 146)
    }

    @ViewBuilder
    private func columnFlagToggles(_ col: Binding<AppDraftCreateColumn>, autoLabel: String) -> some View {
        let pkBinding = Binding<Bool>(
            get: { col.wrappedValue.isPrimaryKey },
            set: { isPk in
                col.wrappedValue.isPrimaryKey = isPk
                if isPk { col.wrappedValue.nullable = false }
            }
        )
        let autoBinding = Binding<Bool>(
            get: { col.wrappedValue.autoIncrementOrIdentity },
            set: { isAuto in
                col.wrappedValue.autoIncrementOrIdentity = isAuto
                if isAuto { col.wrappedValue.nullable = false }
            }
        )
        let notNullBinding = Binding<Bool>(
            get: { col.wrappedValue.isNotNull },
            set: { col.wrappedValue.isNotNull = $0 }
        )
        Toggle("", isOn: pkBinding)
            .labelsHidden()
            .toggleStyle(.checkbox)
            .frame(width: 28)
            .help("设为主键（自动勾选非空）")

        Toggle("", isOn: autoBinding)
            .labelsHidden()
            .toggleStyle(.checkbox)
            .frame(width: 32)
            .help("\(autoLabel)（自动勾选非空）")

        Toggle("", isOn: notNullBinding)
            .labelsHidden()
            .toggleStyle(.checkbox)
            .disabled(col.wrappedValue.isNotNullLocked)
            .frame(width: 32)
            .help("非空（NOT NULL）")
    }

    var ddlPreviewSection: some View {
        AppFormGroupCard(
            title: "实时 DDL 预览",
            trailing: {
                if case let .success(plan) = previewResult {
                    Button {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(plan.combinedSql, forType: .string)
                        didCopyDdl = true
                        Task { @MainActor in
                            try? await Task.sleep(for: .seconds(1.5))
                            didCopyDdl = false
                        }
                    } label: {
                        Label(didCopyDdl ? "已复制" : "复制 DDL", systemImage: didCopyDdl ? "checkmark" : "doc.on.doc")
                    }
                    .controlSize(.small)
                }
            },
            content: {
                switch previewResult {
                case let .success(plan):
                    ReadOnlySqlCodeView(text: plan.combinedSql, dialect: engineKind, wordWrap: true)
                        .frame(height: 120)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                        .overlay(
                            RoundedRectangle(cornerRadius: 6)
                                .strokeBorder(SemanticTokens.separator.opacity(0.75), lineWidth: 0.75)
                        )
                    Text(plan.transactionNotice)
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.secondaryText)
                case let .failure(err):
                    AppInlineCallout(
                        err.localizedDescription,
                        systemImage: "exclamationmark.triangle.fill",
                        color: SemanticTokens.warningAccent
                    )
                }
            }
        )
    }

    var protectedConfirmSection: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "shield.lefthalf.filled")
                .foregroundStyle(SemanticTokens.warningAccent)
            Text("受保护环境：请输入目标库名「\(database)」确认建表")
                .font(.system(size: 12, weight: .medium))
            TextField(database, text: $protectedConfirmText)
                .textFieldStyle(.roundedBorder)
                .font(.system(size: 12, design: .monospaced))
                .frame(width: 170)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(SemanticTokens.warningAccent.opacity(0.10), in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.warningAccent.opacity(0.30), lineWidth: 0.75)
        )
    }

    static func formatDefaultInput(_ kind: AppColumnDefaultKind) -> String {
        switch kind {
        case .none: ""
        case .null: "NULL"
        case let .literal(val): val
        case let .expression(expr): expr
        }
    }

    static func parseDefaultInput(_ raw: String) -> AppColumnDefaultKind {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return .none }
        let upper = trimmed.uppercased()
        if upper == "NULL" { return .null }
        if upper == "CURRENT_TIMESTAMP" || upper == "NOW()" || upper.hasSuffix("()") {
            return .expression(trimmed)
        }
        return .literal(trimmed)
    }
}
