import AppKit
import SwiftUI

/// Step list, confirmation strip, footer, and badge helpers extracted from `TableDdlPreviewPopoverView`.
extension TableDdlPreviewPopoverView {
    func stepsSidebar(_ plan: AppSingleTableDdlPlan) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 6) {
                ForEach(plan.steps) { step in
                    stepCard(step)
                }
                if !plan.uncoveredWarnings.isEmpty {
                    VStack(alignment: .leading, spacing: 3) {
                        ForEach(plan.uncoveredWarnings, id: \.self) { warning in
                            Text(verbatim: "⚠ \(warning)")
                                .font(.system(size: 10))
                                .foregroundStyle(SemanticTokens.warningAccent)
                        }
                    }
                    .padding(.top, 4)
                }
            }
            .padding(8)
        }
        .background(SemanticTokens.subtleSurface)
    }

    func stepCard(_ step: AppDdlPlanStep) -> some View {
        let marker = stepMarker(for: step.targetKind)
        return VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .top, spacing: 6) {
                Text(marker.symbol)
                    .font(.system(size: 10.5, weight: .bold, design: .monospaced))
                    .foregroundStyle(marker.color)
                    .frame(width: 14, alignment: .center)
                Button {
                    actions.onLocateStep(step)
                } label: {
                    Text(verbatim: "\(step.stepIndex + 1). \(step.summary)")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(SemanticTokens.primaryText)
                        .multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .buttonStyle(.plain)
                .help("在表格中定位此项")
                Button {
                    actions.onRevertStep(step)
                } label: {
                    Image(systemName: "arrow.uturn.backward")
                        .font(.system(size: 10))
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .frame(width: 18, height: 18)
                }
                .buttonStyle(.plain)
                .help("撤销此项结构草稿修改")
            }
            if let reason = step.riskReason {
                Text(reason)
                    .font(.system(size: 10))
                    .foregroundStyle(
                        step.riskLevel == .high ? SemanticTokens.dangerAccent : SemanticTokens.warningAccent
                    )
                    .padding(.leading, 20)
            }
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 5)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 4))
        .overlay(
            RoundedRectangle(cornerRadius: 4)
                .strokeBorder(SemanticTokens.separator.opacity(0.45), lineWidth: 0.5)
        )
    }

    func confirmationStrip(for plan: AppSingleTableDdlPlan) -> some View {
        let tint: Color = plan.overallRisk == .high ? SemanticTokens.dangerAccent : SemanticTokens.warningAccent
        return VStack(alignment: .leading, spacing: 6) {
            if needsRiskCheck {
                Toggle(isOn: $riskConfirmed) {
                    Text(
                        plan.overallRisk == .high
                            ? "我已核对上述 DDL，知晓潜在锁表、表重建或数据不可逆风险"
                            : "我已核对上述 DDL，确认在目标环境「\(profile.environmentTag.name)」原位执行"
                    )
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(tint)
                }
                .toggleStyle(.checkbox)
            }
            if needsProtectedInput {
                HStack(spacing: 8) {
                    Image(systemName: "shield.lefthalf.filled")
                        .foregroundStyle(SemanticTokens.warningAccent)
                    Text("受保护环境：输入目标库名 \(state.target.database) 确认提交")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(SemanticTokens.warningAccent)
                    TextField(state.target.database, text: $protectedConfirmInput)
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 11, design: .monospaced))
                        .frame(width: 150)
                    Spacer()
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 7)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(tint.opacity(0.08))
    }

    func applyErrorStrip(_ message: String) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.dangerAccent)
            Text(message)
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(SemanticTokens.dangerAccent)
                .lineLimit(2)
            Spacer()
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(SemanticTokens.dangerAccent.opacity(0.08))
    }

    var footerBar: some View {
        HStack(spacing: 8) {
            copyAndWrapControls
            if let plan {
                Text(plan.transactionNotice)
                    .font(.system(size: 10.5))
                    .foregroundStyle(SemanticTokens.tertiaryText)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            Spacer(minLength: 8)
            primaryApplyButton
        }
        .padding(.horizontal, 10)
        .frame(height: 36)
        .background(SemanticTokens.subtleSurface)
    }

    var copyAndWrapControls: some View {
        HStack(spacing: 4) {
            Button {
                guard let sql = plan?.combinedSql, !sql.isEmpty else { return }
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(sql, forType: .string)
                didCopyFeedback = true
                Task { @MainActor in
                    try? await Task.sleep(for: .seconds(1.5))
                    didCopyFeedback = false
                }
            } label: {
                HStack(spacing: 3) {
                    Image(systemName: didCopyFeedback ? "checkmark" : "doc.on.doc")
                        .font(.system(size: 10.5))
                    Text(didCopyFeedback ? "已复制" : "复制 DDL")
                        .font(.system(size: 11))
                }
                .padding(.horizontal, 6)
                .frame(height: 22)
                .foregroundStyle(didCopyFeedback ? SemanticTokens.successAccent : SemanticTokens.secondaryText)
            }
            .buttonStyle(.plain)
            .disabled(plan == nil)
            .help("复制预览 DDL 到剪贴板")

            Button {
                wordWrap.toggle()
            } label: {
                Image(systemName: "text.word.spacing")
                    .font(.system(size: 10.5))
                    .frame(width: 22, height: 22)
                    .foregroundStyle(wordWrap ? SemanticTokens.environmentDev : SemanticTokens.secondaryText)
                    .background(
                        wordWrap ? SemanticTokens.environmentDev.opacity(0.14) : Color.clear,
                        in: RoundedRectangle(cornerRadius: 4)
                    )
            }
            .buttonStyle(.plain)
            .help(wordWrap ? "关闭自动换行" : "开启自动换行")
        }
    }

    @ViewBuilder
    var primaryApplyButton: some View {
        if let plan, plan.eligibility != .blockedByPolicy {
            let isHigh = plan.overallRisk == .high
            let tint: Color = if plan.eligibility == .directLowRisk, !needsProtectedInput {
                SemanticTokens.successAccent
            } else if isHigh {
                SemanticTokens.dangerAccent
            } else {
                SemanticTokens.warningAccent
            }
            let title = (needsRiskCheck || needsProtectedInput)
                ? "确认执行到「\(profile.environmentTag.name)」"
                : "提交到「\(profile.environmentTag.name)」"
            TableFooterPrimaryActionButton(
                title: title,
                iconName: (needsRiskCheck || needsProtectedInput) ? "shield.lefthalf.filled" : "checkmark.circle.fill",
                tint: tint,
                isBusy: state.isApplyingDdl,
                busyTitle: "执行中…",
                helpText: "在目标表原位执行上述结构变更"
            ) {
                actions.onApply(needsProtectedInput ? protectedConfirmInput : nil, riskConfirmed)
            }
            .disabled(!canExecute)
            .opacity(canExecute ? 1 : 0.45)
        }
    }

    func stepMarker(for kind: AppDdlStepTargetKind) -> (symbol: String, color: Color) {
        switch kind {
        case .addColumn, .addIndex: ("+", SemanticTokens.successAccent)
        case .alterColumn, .alterTable: ("~", SemanticTokens.environmentDev)
        case .dropColumn, .dropIndex: ("−", SemanticTokens.dangerAccent)
        }
    }

    func riskBadge(_ risk: AppSchemaRiskLevel) -> some View {
        let tint: Color = switch risk {
        case .low: SemanticTokens.successAccent
        case .medium: SemanticTokens.warningAccent
        case .high: SemanticTokens.dangerAccent
        }
        return Text(risk.rawValue)
            .font(.system(size: 10, weight: .semibold))
            .foregroundStyle(tint)
            .padding(.horizontal, 6)
            .padding(.vertical, 1.5)
            .background(tint.opacity(0.14), in: Capsule())
    }

    func eligibilityLabel(_ plan: AppSingleTableDdlPlan) -> some View {
        let (text, tint): (String, Color) = switch plan.eligibility {
        case .directLowRisk:
            ("可直接原位执行", SemanticTokens.successAccent)
        case .confirmRequired:
            (
                "需核对风险后原位执行",
                plan.overallRisk == .high ? SemanticTokens.dangerAccent : SemanticTokens.warningAccent
            )
        case .blockedByPolicy:
            ("只读护栏禁止执行", SemanticTokens.dangerAccent)
        }
        return Text(text)
            .font(.system(size: 10.5, weight: .medium))
            .foregroundStyle(tint)
    }
}
