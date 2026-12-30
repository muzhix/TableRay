import AppKit
import SwiftUI

/// Step indicator, Step 1 (file/format), Step 2 (mapping/strategy), and footer controls
/// for `ImportWizardSheet` (`T06` import, `M4-08`).
extension ImportWizardSheet {
    var stepIndicatorBar: some View {
        HStack(spacing: 6) {
            ForEach(ImportWizardStep.allCases) { step in
                let isCurrent = currentStep == step
                let isCompleted = step.rawValue < currentStep.rawValue
                let canJump = canJumpToStep(step)
                Button {
                    if canJump { currentStep = step }
                } label: {
                    HStack(spacing: 5) {
                        Image(
                            systemName: isCompleted
                                ? "checkmark.circle.fill"
                                : (isCurrent ? "circle.inset.filled" : "circle")
                        )
                        .font(.system(size: 11))
                        Text(step.title)
                            .font(.system(size: 11.5, weight: isCurrent ? .semibold : .regular))
                    }
                    .foregroundStyle(
                        isCurrent
                            ? Color.accentColor
                            : (isCompleted ? SemanticTokens.successAccent : SemanticTokens.secondaryText)
                    )
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .frame(maxWidth: .infinity)
                    .background(
                        isCurrent ? Color.accentColor.opacity(0.11) : SemanticTokens.controlBackground,
                        in: RoundedRectangle(cornerRadius: 7)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 7)
                            .strokeBorder(
                                isCurrent ? Color.accentColor.opacity(0.45) : SemanticTokens.separator.opacity(0.55),
                                lineWidth: 0.75
                            )
                    )
                }
                .buttonStyle(.plain)
                .disabled(!canJump)
            }
        }
    }

    @ViewBuilder
    var stepBodyContent: some View {
        switch currentStep {
        case .selectFileAndFormat:
            step1FileAndFormatView
        case .mapColumnsAndStrategy:
            step2MappingAndStrategyView
        case .precheckReview:
            step3PrecheckView
        case .executeAndReceipt:
            step4OutcomeView
        }
    }

    private var step1FileAndFormatView: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            AppFormGroupCard(title: "源文件", subtitle: "经 macOS 系统面板授权，绝不使用服务端 LOAD DATA / COPY 读盘") {
                AppFormRow("CSV 文件", labelWidth: 78, isRequired: true) {
                    TextField("请选择本地 CSV 文件…", text: $csvPath)
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 12, design: .monospaced))
                        .disabled(true)
                    Button("选择 CSV…", action: pickCsvFile)
                }
                if !editableMappings.isEmpty {
                    Text("已检测到 \(editableMappings.count) 列；已自动匹配 \(activeMappings.count) 个目标列。")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.successAccent)
                        .padding(.leading, 88)
                }
            }

            AppFormGroupCard(title: "解析格式与 NULL 哨兵") {
                AppFormRow("字段分隔符", labelWidth: 78) {
                    Picker("字段分隔符", selection: $delimiter) {
                        ForEach(CsvDelimiterOption.allCases) { opt in
                            Text(opt.label).tag(opt)
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.segmented)
                    .frame(width: 280)
                    Spacer(minLength: 0)
                }

                AppFormRow("表头与空值", labelWidth: 78, alignment: .top) {
                    VStack(alignment: .leading, spacing: 6) {
                        Toggle("首行为表头（自动按名称匹配目标列）", isOn: $hasHeader)
                            .toggleStyle(.checkbox)
                            .font(.system(size: 12))
                        Toggle("未加引号空字段视为 NULL（\"\" 严格视为空字符串）", isOn: $unquotedEmptyIsNull)
                            .toggleStyle(.checkbox)
                            .font(.system(size: 12))
                    }
                }

                AppFormRow("NULL 哨兵", labelWidth: 78) {
                    TextField("可选，如 \\N", text: $nullSentinel)
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 12, design: .monospaced))
                        .frame(width: 110)
                    Text("未加引号且完全匹配该标记的单元格将解析为 SQL NULL")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                    Spacer(minLength: 0)
                }
            }
        }
    }

    private var step2MappingAndStrategyView: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            AppFormGroupCard(
                title: "列映射（已启用 \(activeMappings.count) / 共 \(editableMappings.count) 列）",
                subtitle: "取消勾选可跳过 CSV 中的多余列"
            ) {
                HStack(spacing: 10) {
                    Text("启用").frame(width: 34, alignment: .center)
                    Text("CSV 源列").frame(width: 220, alignment: .leading)
                    Spacer().frame(width: 16)
                    Text("目标表列").frame(width: 240, alignment: .leading)
                    Spacer()
                }
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(SemanticTokens.secondaryText)

                Divider().opacity(0.6)

                ForEach($editableMappings) { $mapping in
                    HStack(spacing: 10) {
                        Toggle("", isOn: $mapping.isIncluded)
                            .labelsHidden()
                            .toggleStyle(.checkbox)
                            .frame(width: 34)
                        Text("#\(mapping.csvColumnIndex + 1) \(mapping.csvHeaderName)")
                            .font(.system(size: 12, design: .monospaced))
                            .foregroundStyle(
                                mapping.isIncluded ? SemanticTokens.primaryText : SemanticTokens.tertiaryText
                            )
                            .lineLimit(1)
                            .frame(width: 220, alignment: .leading)
                        Image(systemName: "arrow.right")
                            .font(.system(size: 10))
                            .foregroundStyle(SemanticTokens.tertiaryText)
                            .frame(width: 16)
                        Picker("目标列", selection: $mapping.targetColumnName) {
                            ForEach(targetColumns, id: \.self) { col in
                                Text(col).tag(col)
                            }
                        }
                        .labelsHidden()
                        .disabled(!mapping.isIncluded)
                        .frame(width: 240, alignment: .leading)
                        Spacer()
                    }
                }
            }

            AppFormGroupCard(title: "写入策略与分批事务") {
                AppFormRow("冲突策略", labelWidth: 78) {
                    Picker("冲突策略", selection: $conflictStrategy) {
                        ForEach(AppImportConflictStrategy.allCases) { strategy in
                            Text(strategy.rawValue).tag(strategy)
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.menu)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }

                AppFormRow("每批行数", labelWidth: 78) {
                    TextField("500", text: $batchSizeText)
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 12, design: .monospaced))
                        .frame(width: 84)
                    Text("默认 500 行（1–2000），每批独立短事务提交，遇错即停并回滚该批")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                    Spacer(minLength: 0)
                }
            }
        }
    }

    var protectedConfirmRow: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "shield.lefthalf.filled")
                .foregroundStyle(SemanticTokens.warningAccent)
            Text("受保护环境：请输入目标库名「\(target.database)」确认导入")
                .font(.system(size: 12, weight: .medium))
            TextField(target.database, text: $protectedConfirmText)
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

    @ViewBuilder
    var footerStatusView: some View {
        if let statusMessage {
            HStack(spacing: 5) {
                Image(systemName: statusIsError ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                    .font(.system(size: 11))
                    .foregroundStyle(statusIsError ? SemanticTokens.dangerAccent : SemanticTokens.successAccent)
                Text(statusMessage)
                    .font(.system(size: 11.5))
                    .foregroundStyle(statusIsError ? SemanticTokens.dangerAccent : SemanticTokens.secondaryText)
                    .lineLimit(2)
            }
        } else {
            Text("参数化分批 · 遇错即停 · 禁服务端读本地文件")
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.tertiaryText)
        }
    }

    @ViewBuilder
    var footerActionButtons: some View {
        Button("关闭", role: .cancel, action: onDismiss)
            .keyboardShortcut(.cancelAction)
            .disabled(isImporting)

        switch currentStep {
        case .selectFileAndFormat:
            Button("下一步：列映射 →") {
                currentStep = .mapColumnsAndStrategy
            }
            .buttonStyle(.borderedProminent)
            .disabled(!canAdvanceFromStep1)

        case .mapColumnsAndStrategy:
            Button("← 上一步") {
                currentStep = .selectFileAndFormat
            }
            Button("下一步：全文件预检 →", action: runPrecheckAndAdvance)
                .buttonStyle(.borderedProminent)
                .disabled(!canRunPrecheck)

        case .precheckReview:
            Button("← 调整映射") {
                currentStep = .mapColumnsAndStrategy
            }
            .disabled(isPrechecking)
            Button("导入到「\(environmentTag.name)」", action: runImportAndAdvance)
                .buttonStyle(.borderedProminent)
                .disabled(!canStartImport)

        case .executeAndReceipt:
            if !isImporting {
                Button("返回预检") {
                    currentStep = .precheckReview
                }
            }
        }
    }

    private func canJumpToStep(_ step: ImportWizardStep) -> Bool {
        if isImporting { return false }
        switch step {
        case .selectFileAndFormat: return true
        case .mapColumnsAndStrategy: return canAdvanceFromStep1
        case .precheckReview: return precheckReport != nil || isPrechecking
        case .executeAndReceipt: return importOutcome != nil
        }
    }
}
