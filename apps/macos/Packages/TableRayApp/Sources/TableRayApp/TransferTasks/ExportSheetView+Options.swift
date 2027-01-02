import SwiftUI

extension ExportSheetView {
    var formatSection: some View {
        AppFormGroupCard(title: "格式与编码") {
            if multiTables.isEmpty {
                AppFormRow("导出格式", labelWidth: 82) {
                    Picker("导出格式", selection: $formatKind) {
                        ForEach(FormatKind.allCases) { kind in
                            Text(kind.rawValue).tag(kind)
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.segmented)
                    .frame(width: 248, alignment: .leading)
                    Spacer(minLength: 0)
                }
            }

            switch formatKind {
            case .csv: csvOptionsContent
            case .json: jsonOptionsContent
            case .sql: sqlOptionsContent
            }
        }
    }

    @ViewBuilder
    private var csvOptionsContent: some View {
        AppFormRow("CSV 模式", labelWidth: 82) {
            Picker("CSV 模式", selection: $csvMode) {
                Text("RFC 4180 原始无损交换（默认）").tag(AppCsvExportMode.rfc4180Lossless)
                Text("电子表格安全转义（防公式注入）").tag(AppCsvExportMode.spreadsheetSafe)
            }
            .labelsHidden()
            .pickerStyle(.menu)
            .frame(maxWidth: .infinity, alignment: .leading)

            Toggle("包含表头", isOn: $includeHeader)
                .toggleStyle(.checkbox)
                .font(.system(size: 12))
                .fixedSize()
        }

        AppFormRow("分隔与编码", labelWidth: 82) {
            Picker("分隔符", selection: $csvDelimiter) {
                ForEach(DelimiterChoice.allCases) { item in
                    Text(item.rawValue).tag(item)
                }
            }
            .labelsHidden()
            .pickerStyle(.menu)
            .frame(width: 132, alignment: .leading)

            if csvDelimiter == .custom {
                TextField("|", text: $customDelimiter)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12, design: .monospaced))
                    .frame(width: 44)
            }

            Picker("编码", selection: $csvEncoding) {
                ForEach(AppTextFileEncoding.allCases) { enc in
                    Text(enc.displayTitle).tag(enc)
                }
            }
            .labelsHidden()
            .pickerStyle(.menu)
            .frame(maxWidth: .infinity, alignment: .leading)
        }

        DisclosureGroup("高级选项（NULL 哨兵、换行符、二进制编码）", isExpanded: $showAdvancedOptions) {
            VStack(alignment: .leading, spacing: 8) {
                AppFormRow("NULL 哨兵", labelWidth: 82) {
                    Picker("NULL 哨兵", selection: $nullSentinelKind) {
                        ForEach(NullSentinelChoice.allCases) { item in
                            Text(item.rawValue).tag(item)
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.menu)
                    .frame(width: 168, alignment: .leading)

                    if nullSentinelKind == .custom {
                        TextField("例如 \\N", text: $customNullToken)
                            .textFieldStyle(.roundedBorder)
                            .font(.system(size: 12, design: .monospaced))
                            .frame(width: 112)
                    }
                    Spacer(minLength: 0)
                }

                AppFormRow("换行与二进制", labelWidth: 82) {
                    Picker("换行符", selection: $csvLineEnding) {
                        ForEach(AppLineEnding.allCases) { item in
                            Text(item.displayTitle).tag(item)
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.menu)
                    .frame(maxWidth: .infinity, alignment: .leading)

                    Picker("二进制", selection: $binaryEncoding) {
                        ForEach(AppBinaryEncoding.allCases) { item in
                            Text(item.displayTitle).tag(item)
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.menu)
                    .frame(width: 146, alignment: .leading)
                }
            }
            .padding(.top, 6)
        }
        .font(.system(size: 11.5, weight: .medium))
    }

    @ViewBuilder
    private var jsonOptionsContent: some View {
        AppFormRow("JSON 布局", labelWidth: 82) {
            Picker("JSON 布局", selection: $jsonStyle) {
                Text("标准 JSON 数组 ([...])").tag(AppJsonExportStyle.jsonArray)
                Text("NDJSON（每行一条 JSON）").tag(AppJsonExportStyle.ndjson)
            }
            .labelsHidden()
            .pickerStyle(.menu)
            .frame(maxWidth: .infinity, alignment: .leading)

            if jsonStyle == .jsonArray {
                Toggle("缩进美化", isOn: $jsonPrettyPrint)
                    .toggleStyle(.checkbox)
                    .font(.system(size: 12))
                    .fixedSize()
            }
        }

        AppFormRow("保真与二进制", labelWidth: 82) {
            Toggle("大整数与高精度小数转字符串", isOn: $preserveBigNumbers)
                .toggleStyle(.checkbox)
                .font(.system(size: 12))
            Spacer(minLength: 6)
            Picker("二进制", selection: $binaryEncoding) {
                ForEach(AppBinaryEncoding.allCases) { item in
                    Text(item.displayTitle).tag(item)
                }
            }
            .labelsHidden()
            .pickerStyle(.menu)
            .frame(width: 142, alignment: .leading)
        }
    }

    @ViewBuilder
    private var sqlOptionsContent: some View {
        let supportsDdl = (scopeChoice == .fullQuery && fullQueryDisplaySql == nil) || scopeChoice == .multiTable
        AppFormRow("导出内容", labelWidth: 82) {
            Picker("导出内容", selection: $sqlContent) {
                if supportsDdl {
                    Text(AppSqlDumpContent.structureAndData.displayTitle).tag(AppSqlDumpContent.structureAndData)
                    Text(AppSqlDumpContent.structureOnly.displayTitle).tag(AppSqlDumpContent.structureOnly)
                }
                Text(AppSqlDumpContent.dataOnly.displayTitle).tag(AppSqlDumpContent.dataOnly)
            }
            .labelsHidden()
            .pickerStyle(.menu)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .onChange(of: supportsDdl, initial: true) { _, canDdl in
            if !canDdl { sqlContent = .dataOnly }
        }

        if sqlContent != .structureOnly {
            AppFormRow("INSERT 形态", labelWidth: 82) {
                Picker("INSERT 形态", selection: $sqlInsertKind) {
                    ForEach(SqlInsertChoice.allCases) { item in
                        Text(item.rawValue).tag(item)
                    }
                }
                .labelsHidden()
                .pickerStyle(.menu)
                .frame(maxWidth: .infinity, alignment: .leading)

                Toggle("含列名", isOn: $sqlIncludeColumnNames)
                    .toggleStyle(.checkbox)
                    .font(.system(size: 12))
                    .fixedSize()
            }
        }

        HStack(spacing: 14) {
            Toggle("事务包裹", isOn: $sqlWrapTransaction)
            if supportsDdl, sqlContent != .dataOnly {
                Toggle("DROP TABLE IF EXISTS", isOn: $sqlIncludeDropTable)
                if engineKind == .postgres, sqlIncludeDropTable {
                    Toggle("CASCADE", isOn: $sqlDropCascade)
                }
            }
            if engineKind == .mysql {
                Toggle("临时关闭外键检查", isOn: $sqlDisableFkChecks)
            } else {
                Toggle("同步序列 (setval)", isOn: $sqlSyncSeqOrAi)
            }
        }
        .toggleStyle(.checkbox)
        .font(.system(size: 11.5))

        if scopeChoice == .fullQuery, fullQueryDisplaySql == nil {
            HStack(spacing: 14) {
                Toggle("只读一致性快照（不锁线上写）", isOn: $consistentSnapshot)
                if sqlContent != .dataOnly {
                    Toggle("包含索引、外键与注释", isOn: $sqlIncludeIndexes)
                }
            }
            .toggleStyle(.checkbox)
            .font(.system(size: 11.5))
        } else if scopeChoice == .multiTable, sqlContent != .dataOnly {
            HStack(spacing: 14) {
                Toggle("包含索引、外键与注释", isOn: $sqlIncludeIndexes)
            }
            .toggleStyle(.checkbox)
            .font(.system(size: 11.5))
        }

        if fullQueryDisplaySql != nil {
            AppFormRow("目标表名", labelWidth: 82) {
                TextField("默认 query_result", text: $sqlOverrideTableName)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12, design: .monospaced))
            }
        }
    }

    var resolvedDelimiterByte: UInt8 {
        switch csvDelimiter {
        case .comma: UInt8(ascii: ",")
        case .tab: UInt8(ascii: "\t")
        case .semicolon: UInt8(ascii: ";")
        case .custom: customDelimiter.utf8.first ?? UInt8(ascii: ",")
        }
    }

    var currentExportFormat: AppExportFormat {
        switch formatKind {
        case .csv: buildCsvFormat()
        case .json: buildJsonFormat()
        case .sql: buildSqlFormat()
        }
    }

    private func buildCsvFormat() -> AppExportFormat {
        let sentinel: AppCsvNullSentinel = switch nullSentinelKind {
        case .emptyUnquoted: .emptyUnquoted
        case .backslashN: .custom("\\N")
        case .custom: .custom(customNullToken.isEmpty ? "\\N" : customNullToken)
        }
        return .csv(
            mode: csvMode,
            nullSentinel: sentinel,
            includeHeader: includeHeader,
            delimiter: resolvedDelimiterByte,
            quoteChar: UInt8(ascii: "\""),
            lineEnding: csvLineEnding,
            encoding: csvEncoding,
            binaryEncoding: binaryEncoding
        )
    }

    private func buildJsonFormat() -> AppExportFormat {
        .json(
            style: jsonStyle,
            prettyPrint: jsonPrettyPrint,
            preserveBigNumbersAsString: preserveBigNumbers,
            binaryEncoding: binaryEncoding
        )
    }

    private func buildSqlFormat() -> AppExportFormat {
        let style: AppSqlInsertStyle = switch sqlInsertKind {
        case .singleRow: .singleRow
        case .extended: .extended(maxRowsPerStmt: 500, maxBytesPerStmt: 1_048_576)
        case .insertIgnore: .insertIgnore(maxRowsPerStmt: 500, maxBytesPerStmt: 1_048_576)
        }
        let supportsDdl = (scopeChoice == .fullQuery && fullQueryDisplaySql == nil) || scopeChoice == .multiTable
        let effectiveContent: AppSqlDumpContent = supportsDdl ? sqlContent : .dataOnly
        let trimmedOverride = sqlOverrideTableName.trimmingCharacters(in: .whitespacesAndNewlines)
        return .sqlScript(
            options: AppSqlExportOptions(
                engineKind: engineKind,
                content: effectiveContent,
                insertStyle: style,
                includeColumnNames: sqlIncludeColumnNames,
                includeDropTable: sqlIncludeDropTable,
                dropCascade: sqlDropCascade,
                wrapInTransaction: sqlWrapTransaction,
                disableForeignKeyChecks: sqlDisableFkChecks,
                syncAutoIncrementOrSequence: sqlSyncSeqOrAi,
                includeIndexesAndConstraints: sqlIncludeIndexes,
                overrideTargetTableName: trimmedOverride.isEmpty ? nil : trimmedOverride,
                lineEnding: sqlLineEnding
            )
        )
    }
}
