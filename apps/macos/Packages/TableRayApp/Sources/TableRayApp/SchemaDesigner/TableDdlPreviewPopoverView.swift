import SwiftUI

/// Callbacks for `TableDdlPreviewPopoverView` (keeps SwiftUI initializer signatures concise).
public struct SchemaDdlPreviewActions {
    public let onSetOpen: (Bool) -> Void
    public let onApply: (String?, Bool) -> Void
    public let onLocateStep: (AppDdlPlanStep) -> Void
    public let onRevertStep: (AppDdlPlanStep) -> Void

    public init(
        onSetOpen: @escaping (Bool) -> Void,
        onApply: @escaping (String?, Bool) -> Void,
        onLocateStep: @escaping (AppDdlPlanStep) -> Void,
        onRevertStep: @escaping (AppDdlPlanStep) -> Void
    ) {
        self.onSetOpen = onSetOpen
        self.onApply = onApply
        self.onLocateStep = onLocateStep
        self.onRevertStep = onRevertStep
    }
}

/// Lightweight click-outside-to-dismiss popover anchored on the bottom footer `{} DDL 预览` button.
/// Visually aligned with `TableDdlPopoverView` and supports in-place risk-tiered execution
/// without handoff to SQL tabs (`docs/schema-apply-and-ddl-preview-redesign.md §4`).
public struct TableDdlPreviewPopoverView: View {
    public let state: TableTabDocumentState
    public let profile: AppConnectionProfile
    public let actions: SchemaDdlPreviewActions

    @State var wordWrap = true
    @State var didCopyFeedback = false
    @State var riskConfirmed = false
    @State var protectedConfirmInput = ""

    public init(
        state: TableTabDocumentState,
        profile: AppConnectionProfile,
        actions: SchemaDdlPreviewActions
    ) {
        self.state = state
        self.profile = profile
        self.actions = actions
    }

    var plan: AppSingleTableDdlPlan? {
        state.ddlPreviewPlan
    }

    var needsRiskCheck: Bool {
        plan?.eligibility == .confirmRequired
    }

    var needsProtectedInput: Bool {
        profile.safetyProfile == .protected && plan?.eligibility != .blockedByPolicy
    }

    var protectedInputMatches: Bool {
        !needsProtectedInput
            || protectedConfirmInput.trimmingCharacters(in: .whitespacesAndNewlines) == state.target.database
    }

    var canExecute: Bool {
        guard let plan, plan.eligibility != .blockedByPolicy, !state.isApplyingDdl else { return false }
        return (!needsRiskCheck || riskConfirmed) && protectedInputMatches
    }

    public var body: some View {
        VStack(spacing: 0) {
            headerBar
            Divider()
            contentBody
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            if let plan, plan.eligibility != .blockedByPolicy, needsRiskCheck || needsProtectedInput {
                Divider()
                confirmationStrip(for: plan)
            }
            if let msg = state.ddlApplyMessage, !msg.isEmpty {
                Divider()
                applyErrorStrip(msg)
            }
            Divider()
            footerBar
        }
        .frame(width: 760, height: 430)
        .background(SemanticTokens.textBackground)
        .onChange(of: state.ddlPreviewPlan?.combinedSql) { _, _ in
            riskConfirmed = false
        }
    }

    private var headerBar: some View {
        HStack(spacing: 8) {
            HStack(spacing: 5) {
                Image(systemName: "curlybraces")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(SemanticTokens.environmentDev)
                Text("DDL 预览")
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(SemanticTokens.primaryText)
            }
            if let plan {
                riskBadge(plan.overallRisk)
                eligibilityLabel(plan)
            }
            Spacer(minLength: 8)
            if let plan {
                Text(verbatim: "共 \(plan.steps.count) 步")
                    .font(.system(size: 10.5).monospacedDigit())
                    .foregroundStyle(SemanticTokens.tertiaryText)
            }
        }
        .padding(.horizontal, 12)
        .frame(height: 32)
        .background(SemanticTokens.subtleSurface)
    }

    @ViewBuilder
    private var contentBody: some View {
        if let err = state.ddlPreviewError {
            HStack(alignment: .top, spacing: 8) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(SemanticTokens.warningAccent)
                Text(err)
                    .font(.system(size: 12))
                    .foregroundStyle(SemanticTokens.primaryText)
                Spacer()
            }
            .padding(14)
        } else if let plan {
            HStack(spacing: 0) {
                stepsSidebar(plan)
                    .frame(width: 236)
                Divider()
                ReadOnlySqlCodeView(
                    text: plan.combinedSql,
                    dialect: plan.engineKind,
                    fontSize: 13,
                    wordWrap: wordWrap,
                    onEscape: { actions.onSetOpen(false) }
                )
            }
        } else {
            Text("当前没有待预览的结构变更。")
                .font(.system(size: 12))
                .foregroundStyle(SemanticTokens.tertiaryText)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}
