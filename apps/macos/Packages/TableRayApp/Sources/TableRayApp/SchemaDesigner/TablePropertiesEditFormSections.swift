import AppKit
import SwiftUI

/// Form sections and DDL preview panels extracted from `TablePropertiesEditSheet`.
extension TablePropertiesEditSheet {
    var mysqlStorageSection: some View {
        let engines = SchemaCharsetCatalog.mergedOptions(SchemaCharsetCatalog.mysqlEngines, including: engine)
        let charsets = SchemaCharsetCatalog.mergedOptions(SchemaCharsetCatalog.mysqlCharsets, including: charset)
        let collations = SchemaCharsetCatalog.mysqlCollations(forCharset: charset, including: collation)
        let rowFormats = SchemaCharsetCatalog.mergedOptions(SchemaCharsetCatalog.mysqlRowFormats, including: rowFormat)

        return VStack(alignment: .leading, spacing: 10) {
            sectionTitle("存储与字符集（MySQL 8.4）")
            formRow("存储引擎") {
                Picker("", selection: $engine) {
                    ForEach(engines, id: \.self) { Text($0).tag($0) }
                }
                .labelsHidden()
                .frame(maxWidth: .infinity, alignment: .leading)
                .disabled(!canEdit)
            }
            formRow("默认字符集") {
                Picker("", selection: $charset) {
                    ForEach(charsets, id: \.self) { Text($0).tag($0) }
                }
                .labelsHidden()
                .frame(maxWidth: .infinity, alignment: .leading)
                .disabled(!canEdit)
                .onChange(of: charset) { _, newCharset in
                    let valid = SchemaCharsetCatalog.mysqlCollations(forCharset: newCharset)
                    if !valid.contains(collation) {
                        collation = SchemaCharsetCatalog.mysqlDefaultCollation(forCharset: newCharset)
                    }
                }
            }
            formRow("默认排序规则") {
                Picker("", selection: $collation) {
                    ForEach(collations, id: \.self) { Text($0).tag($0) }
                }
                .labelsHidden()
                .frame(maxWidth: .infinity, alignment: .leading)
                .disabled(!canEdit)
            }
            mysqlConvertAndRowFormatRows(rowFormats: rowFormats)
        }
    }

    private func mysqlConvertAndRowFormatRows(rowFormats: [String]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            formRow("") {
                VStack(alignment: .leading, spacing: 3) {
                    Toggle("同时转换已有字符串列字符集（CONVERT TO · 高风险）", isOn: $convertExistingColumns)
                        .toggleStyle(.checkbox)
                        .font(.system(size: 11.5))
                        .disabled(!canEdit)
                    Text("默认仅修改表级 DEFAULT CHARACTER SET（影响后续新列）；勾选 CONVERT TO 会重建已有字符串列数据，需勾选高风险确认后原位执行。")
                        .font(.system(size: 10.5))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            HStack(spacing: 12) {
                formRow("行格式") {
                    Picker("", selection: $rowFormat) {
                        ForEach(rowFormats, id: \.self) { Text($0).tag($0) }
                    }
                    .labelsHidden()
                    .disabled(!canEdit)
                }
                formRow("自增起始值", labelWidth: 74) {
                    TextField("可选", text: $autoIncrementText)
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 12, design: .monospaced))
                        .disabled(!canEdit)
                }
            }
        }
    }

    var postgresMetaSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            sectionTitle("存储与字符集（PostgreSQL 17）")
            HStack(alignment: .top, spacing: 6) {
                Image(systemName: "info.circle")
                    .font(.system(size: 11.5))
                    .foregroundStyle(SemanticTokens.environmentDev)
                Text("PostgreSQL 字符集（Encoding）在数据库创建时固定，不支持表级修改；单列排序规则（COLLATE）请在结构页右侧「列属性」中为字符串列单独配置。")
                    .font(.system(size: 11))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 6))

            if case let .postgres(tablespace, relkind, hasRls, isPartitioned) = snapshot.tableMeta {
                HStack(spacing: 16) {
                    readonlyChip("表空间", tablespace ?? "pg_default")
                    readonlyChip("对象类型", relkind == "p" ? "分区父表" : "普通表")
                    readonlyChip("行级安全 RLS", hasRls ? "已启用" : "未启用")
                    if isPartitioned {
                        readonlyChip("分区", "已分区")
                    }
                }
            }
        }
    }

    var ddlPreviewSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                sectionTitle("实时 DDL 预览")
                if let plan = previewPlan {
                    riskBadge(plan.overallRisk)
                    if plan.eligibility == .confirmRequired {
                        Text("需核对风险后原位执行")
                            .font(.system(size: 10.5, weight: .medium))
                            .foregroundStyle(
                                plan.overallRisk == .high ? SemanticTokens.dangerAccent : SemanticTokens.warningAccent
                            )
                    } else if plan.eligibility == .directLowRisk {
                        Text("低风险 · 可直接应用")
                            .font(.system(size: 10.5, weight: .medium))
                            .foregroundStyle(SemanticTokens.successAccent)
                    }
                }
                Spacer()
                if let sql = previewPlan?.combinedSql, !sql.isEmpty {
                    Button {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(sql, forType: .string)
                        didCopyDdl = true
                        Task { @MainActor in
                            try? await Task.sleep(for: .seconds(1.5))
                            didCopyDdl = false
                        }
                    } label: {
                        HStack(spacing: 3) {
                            Image(systemName: didCopyDdl ? "checkmark" : "doc.on.doc")
                                .font(.system(size: 10))
                            Text(didCopyDdl ? "已复制" : "复制 DDL")
                                .font(.system(size: 10.5))
                        }
                        .foregroundStyle(didCopyDdl ? SemanticTokens.successAccent : SemanticTokens.secondaryText)
                    }
                    .buttonStyle(.plain)
                }
            }
            if let plan = previewPlan {
                ReadOnlySqlCodeView(text: plan.combinedSql, dialect: snapshot.engineKind, wordWrap: true)
                    .frame(height: 92)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                    .overlay(
                        RoundedRectangle(cornerRadius: 6)
                            .strokeBorder(SemanticTokens.separator.opacity(0.6), lineWidth: 0.5)
                    )
                Text(plan.transactionNotice)
                    .font(.system(size: 10.5))
                    .foregroundStyle(SemanticTokens.tertiaryText)
                if plan.eligibility == .confirmRequired {
                    riskConfirmationRow(plan: plan)
                }
                if plan.eligibility != .blockedByPolicy, profile.safetyProfile == .protected {
                    protectedConfirmationRow
                }
            } else if let previewError {
                errorBanner(previewError)
            }
        }
    }

    private func riskConfirmationRow(plan: AppSingleTableDdlPlan) -> some View {
        let tint: Color = plan.overallRisk == .high ? SemanticTokens.dangerAccent : SemanticTokens.warningAccent
        return Toggle(isOn: $riskConfirmed) {
            Text(
                plan.overallRisk == .high
                    ? "我已核对上述 DDL，知晓潜在锁表、表重建或引用失效风险"
                    : "我已核对上述 DDL，确认原位执行"
            )
            .font(.system(size: 11, weight: .medium))
            .foregroundStyle(tint)
        }
        .toggleStyle(.checkbox)
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(tint.opacity(0.08), in: RoundedRectangle(cornerRadius: 6))
    }

    private var protectedConfirmationRow: some View {
        HStack(spacing: 8) {
            Image(systemName: "shield.lefthalf.filled")
                .foregroundStyle(SemanticTokens.warningAccent)
            Text("受保护环境：输入库名「\(snapshot.identity.database)」确认")
                .font(.system(size: 11, weight: .medium))
            TextField(snapshot.identity.database, text: $protectedConfirmInput)
                .textFieldStyle(.roundedBorder)
                .font(.system(size: 11.5, design: .monospaced))
                .frame(width: 140)
        }
        .padding(8)
        .background(SemanticTokens.warningAccent.opacity(0.08), in: RoundedRectangle(cornerRadius: 6))
    }

    func sectionTitle(_ title: String) -> some View {
        Text(title)
            .font(.system(size: 11.5, weight: .semibold))
            .foregroundStyle(SemanticTokens.secondaryText)
    }

    func formRow(
        _ label: String,
        labelWidth: CGFloat = 88,
        @ViewBuilder content: () -> some View
    ) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text(label)
                .font(.system(size: 11.5))
                .foregroundStyle(SemanticTokens.secondaryText)
                .frame(width: labelWidth, alignment: .trailing)
            content()
        }
    }

    func readonlyChip(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label)
                .font(.system(size: 10))
                .foregroundStyle(SemanticTokens.tertiaryText)
            Text(verbatim: value)
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
        }
    }

    func riskBadge(_ risk: AppSchemaRiskLevel) -> some View {
        let color: Color = switch risk {
        case .low: SemanticTokens.successAccent
        case .medium: SemanticTokens.warningAccent
        case .high: SemanticTokens.dangerAccent
        }
        return Text(risk.rawValue)
            .font(.system(size: 10, weight: .semibold))
            .foregroundStyle(color)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(color.opacity(0.14), in: Capsule())
    }

    func errorBanner(_ message: String) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(SemanticTokens.dangerAccent)
            Text(message)
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.dangerAccent)
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.dangerAccent.opacity(0.1), in: RoundedRectangle(cornerRadius: 6))
    }
}
