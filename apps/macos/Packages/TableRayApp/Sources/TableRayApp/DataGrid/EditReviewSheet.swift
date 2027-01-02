import SwiftUI

/// Target-bound row change review panel (`⌘⇧P`, `DESIGN.md §5.1`, `blueprint.md §6.2`).
///
/// Enforces:
/// - Explicit target identity banner (`EnvironmentTag`, `SafetyProfile`, database/schema/table).
/// - `Object`-level `VerificationItem` hard-blocking with direct jump to readback probe.
/// - `Database`-level `VerificationItem` explicit double-confirmation checkbox.
/// - `Protected` safety profile database-name confirmation input.
/// - Collapsible parameterized SQL preview; NEVER binds `⌘S` to commit.
public struct EditReviewSheet: View {
    public let profile: AppConnectionProfile
    public let plan: AppRowChangePlan
    public let blockingObjectVerification: AppVerificationItem?
    public let openDatabaseVerifications: [AppVerificationItem]
    public let isApplying: Bool
    public let errorMessage: String?
    public let onCancel: () -> Void
    public let onOpenVerificationProbe: (AppVerificationItem) -> Void
    public let onCommit: (AppWriteApproval) -> Void

    @State private var protectedInput = ""
    @State private var acknowledgedDbBanner = false
    @State private var isSqlPreviewExpanded = true

    public init(
        profile: AppConnectionProfile,
        plan: AppRowChangePlan,
        blockingObjectVerification: AppVerificationItem?,
        openDatabaseVerifications: [AppVerificationItem],
        isApplying: Bool,
        errorMessage: String?,
        onCancel: @escaping () -> Void,
        onOpenVerificationProbe: @escaping (AppVerificationItem) -> Void,
        onCommit: @escaping (AppWriteApproval) -> Void
    ) {
        self.profile = profile
        self.plan = plan
        self.blockingObjectVerification = blockingObjectVerification
        self.openDatabaseVerifications = openDatabaseVerifications
        self.isApplying = isApplying
        self.errorMessage = errorMessage
        self.onCancel = onCancel
        self.onOpenVerificationProbe = onOpenVerificationProbe
        self.onCommit = onCommit
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            targetIdentityHeader
            if let blocking = blockingObjectVerification {
                objectBlockedBanner(blocking)
            }
            if !openDatabaseVerifications.isEmpty {
                databaseVerificationAckBox
            }
            if plan.requiresProtectedConfirmation {
                protectedConfirmationBox
            }
            if let errorMessage {
                Text(errorMessage)
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.dangerAccent)
            }
            changeSummaryScrollView
            DisclosureGroup("参数化 SQL 预览（\(plan.previewSql.count) 条 · 提交前零写锁）", isExpanded: $isSqlPreviewExpanded) {
                ScrollView {
                    Text(
                        RowChangeSqlPreviewFormatter.highlightedSql(
                            plan.previewSql.joined(separator: "\n"),
                            engineKind: profile.engineKind
                        )
                    )
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(8)
                }
                .frame(maxHeight: 150)
                .background(SemanticTokens.canvasSurface, in: RoundedRectangle(cornerRadius: 6))
                .overlay(
                    RoundedRectangle(cornerRadius: 6)
                        .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.75)
                )
            }
            Divider()
            footerActions
        }
        .padding(SemanticTokens.spacingLG)
        .frame(width: 640, height: 540)
    }

    private var targetIdentityHeader: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            EnvironmentBadge(
                tag: profile.environmentTag,
                safetyProfile: profile.safetyProfile,
                isDemoData: false
            )
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: targetQualifiedPath)
                    .font(.headline.monospaced())
                Text(
                    "计划 \(plan.planId) · 新增 \(plan.insertCount) · 修改 \(plan.updateCount) · 删除 \(plan.deleteCount)"
                )
                .font(.caption)
                .foregroundStyle(SemanticTokens.secondaryText)
            }
            Spacer()
        }
    }

    private var targetQualifiedPath: String {
        if let schema = plan.target.schema, !schema.isEmpty {
            return "\(profile.name) · \(plan.target.database).\(schema).\(plan.target.objectName)"
        }
        return "\(profile.name) · \(plan.target.database).\(plan.target.objectName)"
    }

    private func objectBlockedBanner(_ item: AppVerificationItem) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "exclamationmark.octagon.fill")
                .foregroundStyle(SemanticTokens.dangerAccent)
            VStack(alignment: .leading, spacing: 2) {
                Text("连接已断开，\(plan.target.objectName) 提交结果待核实（已锁定本表写入）")
                    .font(.callout.weight(.semibold))
                Text("请先完成一键只读核验或带原因手动消警，才能向本表提交新修改。")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
            Spacer()
            Button("立即核验") {
                onOpenVerificationProbe(item)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.small)
        }
        .padding(SemanticTokens.spacingSM)
        .background(SemanticTokens.dangerAccent.opacity(0.12), in: RoundedRectangle(cornerRadius: 8))
    }

    private var databaseVerificationAckBox: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(SemanticTokens.warningAccent)
                Text("当前库存在 \(openDatabaseVerifications.count) 项未决手写 SQL 待核实项")
                    .font(.callout.weight(.semibold))
            }
            Toggle(
                "我已知晓当前库存在未决手写 SQL 待核实项，仍确认向 \(plan.target.objectName) 提交本次修改",
                isOn: $acknowledgedDbBanner
            )
            .font(.caption)
        }
        .padding(SemanticTokens.spacingSM)
        .background(SemanticTokens.warningAccent.opacity(0.10), in: RoundedRectangle(cornerRadius: 8))
    }

    private var protectedConfirmationBox: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("受保护环境：请输入目标库名 \(plan.protectedTargetLabel) 确认提交")
                .font(.callout.weight(.semibold))
                .foregroundStyle(SemanticTokens.warningAccent)
            TextField("输入 \(plan.protectedTargetLabel)", text: $protectedInput)
                .textFieldStyle(.roundedBorder)
                .font(.body.monospaced())
        }
        .padding(SemanticTokens.spacingSM)
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 8))
    }

    private var changeSummaryScrollView: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 8) {
                ForEach(Array(plan.steps.enumerated()), id: \.offset) { _, step in
                    EditReviewStepCard(step: step)
                }
            }
        }
        .frame(maxHeight: .infinity)
    }

    private var footerActions: some View {
        HStack {
            Text("短事务锁定复核全部已加载非生成列，任一冲突整批回滚")
                .font(.caption)
                .foregroundStyle(SemanticTokens.tertiaryText)
            Spacer()
            Button("返回编辑", role: .cancel, action: onCancel)
                .keyboardShortcut(.cancelAction)
                .disabled(isApplying)
            Button {
                let approval = AppWriteApproval(
                    expectedConfigRevision: profile.configRevision,
                    protectedConfirmationText: plan.requiresProtectedConfirmation ? protectedInput : nil,
                    acknowledgedDbVerifications: acknowledgedDbBanner
                        ? openDatabaseVerifications.map(\.verificationId)
                        : []
                )
                onCommit(approval)
            } label: {
                if isApplying {
                    ProgressView().controlSize(.small)
                } else {
                    Text("提交到「\(profile.environmentTag.name)」")
                }
            }
            .buttonStyle(.borderedProminent)
            .disabled(!canSubmit)
        }
    }

    private var canSubmit: Bool {
        if isApplying || blockingObjectVerification != nil {
            return false
        }
        if !openDatabaseVerifications.isEmpty, !acknowledgedDbBanner {
            return false
        }
        if plan.requiresProtectedConfirmation {
            let trimmed = protectedInput.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed != plan.protectedTargetLabel, trimmed != profile.name {
                return false
            }
        }
        return true
    }
}

private struct EditReviewStepCard: View {
    let step: AppRowPlanStep

    var body: some View {
        switch step {
        case let .insert(draft):
            insertCard(draft)
        case let .update(draft):
            updateCard(draft)
        case let .delete(draft):
            deleteCard(draft)
        }
    }

    private func insertCard(_ draft: AppRowInsertDraft) -> some View {
        let cellsDesc = draft.cells
            .map { "\($0.columnName)=\(TypedValueFormatter.gridDisplay(for: $0.value).text)" }
            .joined(separator: " · ")
        return VStack(alignment: .leading, spacing: 4) {
            Text("+ 新增行 (\(draft.clientRowKey))")
                .font(.caption.weight(.semibold))
                .foregroundStyle(SemanticTokens.successAccent)
            Text(cellsDesc)
                .font(.caption.monospaced())
                .foregroundStyle(SemanticTokens.secondaryText)
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 6))
    }

    private func updateCard(_ draft: AppRowUpdateDraft) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("• 修改行 (\(pkText(draft.rowIdentity)))")
                .font(.caption.weight(.semibold))
                .foregroundStyle(SemanticTokens.environmentDev)
            ForEach(draft.changedCells, id: \.columnName) { cell in
                let orig = draft.loadedOriginalCells.first { $0.columnName == cell.columnName }?.value ?? .null
                HStack(spacing: 6) {
                    Text(verbatim: cell.columnName).font(.caption.monospaced().weight(.semibold))
                    Text(verbatim: TypedValueFormatter.gridDisplay(for: orig).text)
                        .font(.caption.monospaced())
                        .foregroundStyle(SemanticTokens.tertiaryText)
                    Text("→").font(.caption)
                    Text(verbatim: TypedValueFormatter.gridDisplay(for: cell.value).text)
                        .font(.caption.monospaced())
                        .foregroundStyle(SemanticTokens.primaryText)
                }
            }
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 6))
    }

    private func deleteCard(_ draft: AppRowDeleteDraft) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("− 删除行 (\(pkText(draft.rowIdentity)))")
                .font(.caption.weight(.semibold))
                .foregroundStyle(SemanticTokens.dangerAccent)
            Text("提交时将锁定并复核整行已加载列，匹配后删除")
                .font(.caption)
                .foregroundStyle(SemanticTokens.secondaryText)
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.dangerAccent.opacity(0.08), in: RoundedRectangle(cornerRadius: 6))
    }

    private func pkText(_ rowId: AppRowIdentity) -> String {
        rowId.pkValues
            .map { "\($0.columnName)=\(TypedValueFormatter.exactRawString(for: $0.value))" }
            .joined(separator: ", ")
    }
}
