import AppKit
import SwiftUI

/// Non-modal collapsible bottom drawer displaying syntax-highlighted dialect DDL preview,
/// interactive step list (click-to-locate & per-step revert), and protected-environment confirmation
/// (`docs/schema-views-unification-redesign.md §5.1`).
public struct TableDdlPreviewDrawer: View {
    public let state: TableTabDocumentState
    public let profile: AppConnectionProfile
    @Binding public var drawerHeight: CGFloat
    public let maxDrawerHeight: CGFloat
    public let onClose: () -> Void
    public let onCopySql: (String) -> Void
    public let onOpenInSqlTab: (String) -> Void
    public let onApplyAllowed: (String?) -> Void
    public let onLocateStep: (AppDdlPlanStep) -> Void
    public let onRevertStep: (AppDdlPlanStep) -> Void

    @State private var protectedConfirmInput = ""
    @State private var dragStartHeight: CGFloat?

    public init(
        state: TableTabDocumentState,
        profile: AppConnectionProfile,
        drawerHeight: Binding<CGFloat>,
        maxDrawerHeight: CGFloat = 380,
        onClose: @escaping () -> Void,
        onCopySql: @escaping (String) -> Void,
        onOpenInSqlTab: @escaping (String) -> Void,
        onApplyAllowed: @escaping (String?) -> Void,
        onLocateStep: @escaping (AppDdlPlanStep) -> Void,
        onRevertStep: @escaping (AppDdlPlanStep) -> Void
    ) {
        self.state = state
        self.profile = profile
        _drawerHeight = drawerHeight
        self.maxDrawerHeight = maxDrawerHeight
        self.onClose = onClose
        self.onCopySql = onCopySql
        self.onOpenInSqlTab = onOpenInSqlTab
        self.onApplyAllowed = onApplyAllowed
        self.onLocateStep = onLocateStep
        self.onRevertStep = onRevertStep
    }

    private var effectiveHeight: CGFloat {
        min(drawerHeight, max(120, maxDrawerHeight))
    }

    public var body: some View {
        VStack(spacing: 0) {
            resizeHandle
            headerBar
            Divider()
            contentBody
        }
        .frame(height: effectiveHeight)
        .background(SemanticTokens.textBackground)
    }

    private var resizeHandle: some View {
        ZStack {
            Rectangle()
                .fill(SemanticTokens.separator)
                .frame(height: 1)
            Capsule()
                .fill(SemanticTokens.tertiaryText.opacity(0.45))
                .frame(width: 34, height: 3)
        }
        .frame(maxWidth: .infinity)
        .frame(height: 7)
        .contentShape(Rectangle())
        .onHover { hovering in
            if hovering {
                NSCursor.resizeUpDown.push()
            } else {
                NSCursor.pop()
            }
        }
        .gesture(
            DragGesture(minimumDistance: 1)
                .onChanged { value in
                    let base = dragStartHeight ?? effectiveHeight
                    if dragStartHeight == nil {
                        dragStartHeight = base
                    }
                    let proposed = base - value.translation.height
                    drawerHeight = min(max(120, maxDrawerHeight), max(120, proposed))
                }
                .onEnded { _ in
                    dragStartHeight = nil
                }
        )
    }

    private var headerBar: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            HStack(spacing: 5) {
                Image(systemName: "curlybraces")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(SemanticTokens.environmentDev)
                Text("DDL 预览")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(SemanticTokens.primaryText)
            }

            if let plan = state.ddlPreviewPlan {
                riskBadge(plan.overallRisk)
                eligibilityBadge(plan.eligibility)
            }

            Spacer(minLength: 6)

            if let plan = state.ddlPreviewPlan {
                flatHeaderButton(title: "复制 DDL", icon: "doc.on.doc") {
                    onCopySql(plan.combinedSql)
                }
                flatHeaderButton(title: "发到 SQL 标签", icon: "arrow.up.forward.square") {
                    onOpenInSqlTab(plan.combinedSql)
                }
            }

            Button(action: onClose) {
                Image(systemName: "xmark")
                    .font(.system(size: 10.5, weight: .semibold))
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .foregroundStyle(SemanticTokens.secondaryText)
            .help("收起 DDL 预览抽屉 (Esc)")
        }
        .padding(.horizontal, SemanticTokens.spacingSM)
        .frame(height: 28)
        .background(SemanticTokens.chromeBarBackground)
    }

    private func flatHeaderButton(title: String, icon: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 3) {
                Image(systemName: icon)
                    .font(.system(size: 10))
                Text(title)
                    .font(.system(size: 11))
            }
            .padding(.horizontal, 7)
            .frame(height: 20)
            .foregroundStyle(SemanticTokens.primaryText)
            .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 4))
            .overlay(
                RoundedRectangle(cornerRadius: 4)
                    .strokeBorder(SemanticTokens.separator.opacity(0.6), lineWidth: 0.5)
            )
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder
    private var contentBody: some View {
        if let err = state.ddlPreviewError {
            HStack(spacing: 8) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(SemanticTokens.warningAccent)
                Text(err)
                    .font(.system(size: 12))
                    .foregroundStyle(SemanticTokens.primaryText)
                Spacer()
            }
            .padding(12)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        } else if let plan = state.ddlPreviewPlan {
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    stepsList(plan)
                        .frame(width: 248)
                    Divider()
                    ReadOnlySqlCodeView(
                        text: plan.combinedSql,
                        dialect: plan.dialect,
                        fontSize: 12,
                        wordWrap: true,
                        onEscape: onClose
                    )
                }
                .frame(maxHeight: .infinity)

                if profile.safetyProfile == .protected, plan.eligibility == .executableAllowed {
                    Divider()
                    protectedConfirmBar
                }

                Divider()
                transactionFooterBar(plan)
            }
        } else {
            Text("当前没有待预览的结构变更。")
                .font(.caption)
                .foregroundStyle(SemanticTokens.tertiaryText)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func stepsList(_ plan: AppSingleTableDdlPlan) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 5) {
                ForEach(plan.steps) { step in
                    stepRowCard(step)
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
}

private extension TableDdlPreviewDrawer {
    func stepRowCard(_ step: AppDdlPlanStep) -> some View {
        let marker = stepMarker(for: step.targetKind)
        return VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .top, spacing: 6) {
                Text(marker.symbol)
                    .font(.system(size: 10.5, weight: .bold, design: .monospaced))
                    .foregroundStyle(marker.color)
                    .frame(width: 14, alignment: .center)

                Button {
                    onLocateStep(step)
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
                    onRevertStep(step)
                } label: {
                    Image(systemName: "arrow.uturn.backward")
                        .font(.system(size: 10))
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .frame(width: 18, height: 18)
                }
                .buttonStyle(.plain)
                .help("撤销此项结构草稿修改")
            }

            if let reason = step.blockReason {
                Text(reason)
                    .font(.system(size: 10))
                    .foregroundStyle(SemanticTokens.warningAccent)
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

    func stepMarker(for kind: AppDdlStepTargetKind) -> (symbol: String, color: Color) {
        switch kind {
        case .addColumn, .addIndex: ("+", SemanticTokens.successAccent)
        case .alterColumn, .alterTable: ("~", SemanticTokens.environmentDev)
        case .dropColumn, .dropIndex: ("−", SemanticTokens.dangerAccent)
        }
    }

    func transactionFooterBar(_ plan: AppSingleTableDdlPlan) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "info.circle")
                .font(.system(size: 10))
                .foregroundStyle(SemanticTokens.tertiaryText)
            Text(plan.transactionNotice)
                .font(.system(size: 10.5))
                .foregroundStyle(SemanticTokens.tertiaryText)
                .lineLimit(1)
            Spacer(minLength: 8)
            if let msg = state.ddlApplyMessage {
                Text(msg)
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(SemanticTokens.dangerAccent)
                    .lineLimit(1)
            }
        }
        .padding(.horizontal, SemanticTokens.spacingSM)
        .frame(height: 22)
        .background(SemanticTokens.subtleSurface)
    }

    var protectedConfirmBar: some View {
        HStack(spacing: 8) {
            Image(systemName: "shield.lefthalf.filled")
                .foregroundStyle(SemanticTokens.warningAccent)
            Text("受保护环境：输入目标库名 \(state.target.database) 确认提交")
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(SemanticTokens.warningAccent)
            TextField(state.target.database, text: $protectedConfirmInput)
                .textFieldStyle(.roundedBorder)
                .font(.system(size: 11, design: .monospaced))
                .frame(width: 148)
            Spacer()
            TableFooterPrimaryActionButton(
                title: "确认提交到「\(profile.environmentTag.name)」",
                iconName: "shield.lefthalf.filled",
                tint: SemanticTokens.warningAccent,
                isBusy: state.isApplyingDdl,
                busyTitle: "执行中…",
                helpText: "校验目标库名后执行白名单 DDL"
            ) {
                onApplyAllowed(protectedConfirmInput)
            }
            .disabled(
                state.isApplyingDdl
                    || protectedConfirmInput.trimmingCharacters(in: .whitespacesAndNewlines)
                    != state.target.database
            )
            .opacity(
                protectedConfirmInput.trimmingCharacters(in: .whitespacesAndNewlines)
                    == state.target.database ? 1 : 0.45
            )
        }
        .padding(.horizontal, SemanticTokens.spacingSM)
        .padding(.vertical, 5)
        .background(SemanticTokens.warningAccent.opacity(0.08))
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

    func eligibilityBadge(_ eligibility: AppDdlExecutionEligibility) -> some View {
        switch eligibility {
        case .executableAllowed:
            Text("白名单可直执")
                .font(.system(size: 10.5, weight: .medium))
                .foregroundStyle(SemanticTokens.successAccent)
        case .planOnlyHighRisk:
            Text("仅计划（高风险 · 请发 SQL 标签）")
                .font(.system(size: 10.5, weight: .medium))
                .foregroundStyle(SemanticTokens.warningAccent)
        case .blockedByPolicy:
            Text("只读护栏禁止执行")
                .font(.system(size: 10.5, weight: .medium))
                .foregroundStyle(SemanticTokens.dangerAccent)
        }
    }
}
