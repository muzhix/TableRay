import AppKit
import SwiftUI
import UniformTypeIdentifiers

extension ExportSheetView {
    var preferredSheetHeight: CGFloat {
        if !multiTables.isEmpty { return 680 }
        if scopeChoice == .fullQuery, fullQueryDisplaySql != nil { return 690 }
        if formatKind == .sql { return 660 }
        return showAdvancedOptions || showColumnProjection ? 660 : 616
    }

    var scopeSection: some View {
        AppFormGroupCard(title: "导出范围", subtitle: "三选一互斥") {
            VStack(alignment: .leading, spacing: 8) {
                scopeOptionRow(
                    choice: .selection,
                    title: unloadedCellCount > 0
                        ? "当前选中 \(selectionRowCount) 行（自动回读 \(unloadedCellCount) 个超长字段）"
                        : "当前选中 \(selectionRowCount) 行",
                    detail: selectionRowCount == 0 ? "未选中行" : nil,
                    disabled: selectionRowCount == 0
                )
                scopeOptionRow(
                    choice: .loadedBuffer,
                    title: isLoadedTruncated
                        ? "当前已读 \(loadedRowCount) 行（结果已截断，非全量）"
                        : "当前已读结果 \(loadedRowCount) 行",
                    detail: loadedRowCount == 0 ? "无已读结果" : nil,
                    disabled: loadedRowCount == 0
                )
                if supportsFullExport {
                    scopeOptionRow(
                        choice: .fullQuery,
                        title: "发起全量流式读取导出（无分页上限）",
                        detail: fullQueryDisplaySql == nil ? "只读游标流式拉取" : "需核对 SQL",
                        disabled: false
                    )
                }
            }

            if scopeChoice == .fullQuery, let sql = fullQueryDisplaySql {
                Divider().opacity(0.6)
                VStack(alignment: .leading, spacing: 6) {
                    Text("全量导出将重新向目标库执行以下只读 SQL，请核对后显式确认：")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(SemanticTokens.warningAccent)
                    ReadOnlySqlCodeView(text: sql, dialect: engineKind)
                        .frame(minHeight: 54, maxHeight: 78)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                    Toggle("我已核对目标环境与上述 SQL，确认发起全量只读流式导出", isOn: $confirmedSqlReexec)
                        .toggleStyle(.checkbox)
                        .font(.system(size: 11.5))
                }
            }
        }
    }

    var multiTableSection: some View {
        AppFormGroupCard(
            title: "选择要导出的表（\(checkedMultiTableIds.count)/\(multiTables.count)）",
            subtitle: "合并输出为单份原子 SQL 文件"
        ) {
            HStack(spacing: 8) {
                Button("全选") {
                    checkedMultiTableIds = Set(multiTables.map(Self.tableKey))
                }
                .controlSize(.small)
                Button("清空") {
                    checkedMultiTableIds.removeAll()
                }
                .controlSize(.small)
                Spacer()
                Toggle("只读一致性快照（不锁写）", isOn: $consistentSnapshot)
                    .toggleStyle(.checkbox)
                    .font(.system(size: 11.5))
                Toggle("单表出错跳过继续", isOn: $continueOnTableError)
                    .toggleStyle(.checkbox)
                    .font(.system(size: 11.5))
            }
            ScrollView {
                let distinctSchemas = Set(multiTables.compactMap(\.schema))
                let showSchemaPrefix = distinctSchemas.count > 1
                LazyVStack(alignment: .leading, spacing: 4) {
                    ForEach(multiTables, id: \.self) { tbl in
                        let key = Self.tableKey(tbl)
                        let displayName = if showSchemaPrefix, let schema = tbl.schema, !schema.isEmpty {
                            "\(schema).\(tbl.objectName)"
                        } else {
                            tbl.objectName
                        }
                        Toggle(
                            isOn: Binding(
                                get: { checkedMultiTableIds.contains(key) },
                                set: { isOn in
                                    if isOn {
                                        checkedMultiTableIds.insert(key)
                                    } else {
                                        checkedMultiTableIds.remove(key)
                                    }
                                }
                            )
                        ) {
                            Text(displayName)
                                .font(.system(size: 12, design: .monospaced))
                        }
                        .toggleStyle(.checkbox)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(6)
            }
            .frame(height: 110)
            .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 6))
            .overlay(
                RoundedRectangle(cornerRadius: 6)
                    .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 1)
            )
        }
    }

    func scopeOptionRow(
        choice: ExportScopeChoice,
        title: String,
        detail: String?,
        disabled: Bool
    ) -> some View {
        let isSelected = scopeChoice == choice
        return Button {
            guard !disabled else { return }
            scopeChoice = choice
        } label: {
            HStack(spacing: 8) {
                Image(systemName: isSelected ? "largecircle.fill.circle" : "circle")
                    .font(.system(size: 13))
                    .foregroundStyle(
                        disabled
                            ? SemanticTokens.tertiaryText
                            : (isSelected ? SemanticTokens.interactiveAccent : SemanticTokens.secondaryText)
                    )
                Text(title)
                    .font(.system(size: 12.5))
                    .foregroundStyle(disabled ? SemanticTokens.tertiaryText : SemanticTokens.primaryText)
                Spacer(minLength: 4)
                if let detail {
                    Text(detail)
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(disabled)
    }

    var columnProjectionSection: some View {
        AppFormGroupCard(
            title: "列子集投影（\(checkedColumnNames.count)/\(availableColumns.count)）"
        ) {
            DisclosureGroup(
                checkedColumnNames.count == availableColumns.count ? "导出全部列（点击按需裁剪）" : "已自定义列子集",
                isExpanded: $showColumnProjection
            ) {
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 8) {
                        Button("全选") { checkedColumnNames = Set(availableColumns.map(\.name)) }
                            .controlSize(.small)
                        Button("清空") { checkedColumnNames.removeAll() }
                            .controlSize(.small)
                        Spacer()
                    }
                    ScrollView {
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), alignment: .leading)], spacing: 4) {
                            ForEach(availableColumns, id: \.ordinal) { col in
                                Toggle(
                                    isOn: Binding(
                                        get: { checkedColumnNames.contains(col.name) },
                                        set: { isOn in
                                            if isOn {
                                                checkedColumnNames.insert(col.name)
                                            } else {
                                                checkedColumnNames.remove(col.name)
                                            }
                                        }
                                    )
                                ) {
                                    Text(col.name)
                                        .font(.system(size: 11.5, design: .monospaced))
                                        .lineLimit(1)
                                }
                                .toggleStyle(.checkbox)
                            }
                        }
                        .padding(4)
                    }
                    .frame(height: 84)
                }
                .padding(.top, 4)
            }
            .font(.system(size: 11.5, weight: .medium))
        }
    }

    func previewSection(sample: AppExportPreviewSample) -> some View {
        AppFormGroupCard(
            title: "输出语义实时预览",
            subtitle: formatKind == .sql
                ? "基于方言转储发射器生成（含精确字面量与转义）"
                : "含 NULL、空串 \"\"、公式文本、负小数与 UInt64 最大值"
        ) {
            if formatKind == .sql {
                ReadOnlySqlCodeView(text: sample.previewText, dialect: engineKind)
                    .frame(minHeight: 86, maxHeight: 120)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
            } else {
                AppCodePreviewBox(text: sample.previewText, minHeight: 80, maxHeight: 108)
            }

            let isLosslessInfoNotice = formatKind == .csv && csvMode == .rfc4180Lossless
            ForEach(sample.warnings, id: \.self) { warning in
                AppInlineCallout(
                    warning,
                    systemImage: isLosslessInfoNotice ? "info.circle.fill" : "exclamationmark.triangle.fill",
                    color: isLosslessInfoNotice ? SemanticTokens.interactiveAccent : SemanticTokens.warningAccent
                )
            }
        }
    }

    var canExport: Bool {
        let needsColumns = !availableColumns.isEmpty
            && multiTables.isEmpty
            && (formatKind != .sql || sqlContent != .structureOnly)
        if needsColumns, checkedColumnNames.isEmpty {
            return false
        }
        switch scopeChoice {
        case .selection: return selectionRowCount > 0
        case .loadedBuffer: return loadedRowCount > 0
        case .fullQuery:
            return supportsFullExport && (fullQueryDisplaySql == nil || confirmedSqlReexec)
        case .multiTable:
            return !checkedMultiTableIds.isEmpty
        }
    }

    func presentSavePanel(format: AppExportFormat) {
        let panel = NSSavePanel()
        panel.canCreateDirectories = true
        let ext: String = switch formatKind {
        case .csv: csvDelimiter == .tab ? "tsv" : "csv"
        case .json: jsonStyle == .ndjson ? "ndjson" : "json"
        case .sql: "sql"
        }
        let sanitized = targetLabel
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: ":", with: "_")
            .replacingOccurrences(of: " ", with: "_")
        panel.nameFieldStringValue = "\(sanitized).\(ext)"
        panel.allowedContentTypes = allowedSaveContentTypes()
        guard panel.runModal() == .OK, let url = panel.url else { return }

        let allChecked = availableColumns.isEmpty || checkedColumnNames.count == availableColumns.count
        let selectedCols: [String]? = allChecked
            ? nil
            : availableColumns.map(\.name).filter { checkedColumnNames.contains($0) }
        let chosenTables = multiTables.filter { checkedMultiTableIds.contains(Self.tableKey($0)) }
        onStartExport(
            ExportSubmissionRequest(
                scopeChoice: scopeChoice,
                format: format,
                destinationURL: url,
                selectedColumns: selectedCols,
                selectedMultiTables: chosenTables,
                consistentSnapshot: consistentSnapshot,
                continueOnTableError: continueOnTableError
            )
        )
    }

    private func allowedSaveContentTypes() -> [UTType] {
        switch formatKind {
        case .csv:
            return csvDelimiter == .tab ? [.tabSeparatedText, .plainText] : [.commaSeparatedText, .plainText]
        case .json:
            return [.json, .plainText]
        case .sql:
            if let sqlType = UTType(filenameExtension: "sql") {
                return [sqlType, .plainText]
            }
            return [.plainText]
        }
    }
}
