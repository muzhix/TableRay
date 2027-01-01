import SwiftUI

/// Fixed top direction-lock header bar for the dedicated Schema Compare window (`plan-m5.md §3.5.2`).
/// Always keeps both environment badges, direction arrow (`期望结构 -> 准备修改`), and reverse/staleness controls visible.
public struct SchemaCompareHeaderBar: View {
    @Bindable public var viewModel: SchemaCompareViewModel
    public let isCompactWidth: Bool

    public init(viewModel: SchemaCompareViewModel, isCompactWidth: Bool) {
        self.viewModel = viewModel
        self.isCompactWidth = isCompactWidth
    }

    public var body: some View {
        VStack(spacing: 0) {
            directionLockRow
            if viewModel.isConfigStale, let detail = viewModel.staleConfigDetail {
                staleConfigBanner(detail: detail)
            }
            if viewModel.hasStrictSafetyGuard {
                safetyGuardBanner
            }
            if let banner = viewModel.statusBanner {
                statusNotificationBanner(message: banner.message, isWarning: banner.isWarning)
            }
            if let err = viewModel.errorMessage {
                errorNotificationBanner(message: err)
            }
        }
        .background(SemanticTokens.chromeBarBackground)
    }

    private var directionLockRow: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            SchemaCompareEndpointHeaderCard(
                roleTitle: "期望结构（源端）",
                snapshot: viewModel.desiredSnapshot,
                profile: viewModel.desiredProfile,
                fallbackScope: scopeFallback(database: viewModel.desiredDatabase, schema: viewModel.desiredSchema),
                isTargetSide: false,
                onTap: { viewModel.isEndpointSheetPresented = true }
            )

            VStack(spacing: 2) {
                Image(systemName: "arrow.right")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(SemanticTokens.interactiveAccent)
                Button {
                    viewModel.reverseDirection()
                } label: {
                    Label(isCompactWidth ? "反转" : "反转方向", systemImage: "arrow.left.arrow.right")
                        .font(.system(size: 11, weight: .medium))
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .disabled(viewModel.isCapturing)
                .help("互换期望端与目标端，并清空全部已勾选差异与改名裁决")
                .accessibilityIdentifier("schemaCompare.reverseDirectionButton")
            }

            SchemaCompareEndpointHeaderCard(
                roleTitle: "准备修改（目标端）",
                snapshot: viewModel.targetSnapshot,
                profile: viewModel.targetProfile,
                fallbackScope: scopeFallback(database: viewModel.targetDatabase, schema: viewModel.targetSchema),
                isTargetSide: true,
                onTap: { viewModel.isEndpointSheetPresented = true }
            )

            Spacer(minLength: 4)
            headerActionButtons
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 8)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(directionAccessibilitySummary)
        .accessibilityIdentifier("schemaCompare.directionHeaderBar")
    }

    private var headerActionButtons: some View {
        HStack(spacing: 6) {
            Button {
                viewModel.isEndpointSheetPresented = true
            } label: {
                Label(isCompactWidth ? "配置" : "配置双端…", systemImage: "slider.horizontal.3")
                    .font(.system(size: 12))
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .accessibilityIdentifier("schemaCompare.configureEndpointsButton")

            Button {
                Task { await viewModel.captureAndCompare() }
            } label: {
                if viewModel.isCapturing {
                    ProgressView().controlSize(.small)
                } else {
                    Label(
                        viewModel.desiredSnapshot == nil ? "开始比较" : "重新采集",
                        systemImage: "arrow.clockwise"
                    )
                    .font(.system(size: 12, weight: .medium))
                }
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.small)
            .disabled(viewModel.isCapturing || viewModel.desiredProfile == nil || viewModel.targetProfile == nil)
            .accessibilityIdentifier("schemaCompare.captureButton")

            if isCompactWidth {
                Button {
                    viewModel.exportMigrationBundle(mode: .singleSqlFile)
                } label: {
                    Label("导出", systemImage: "square.and.arrow.up")
                        .font(.system(size: 12, weight: .medium))
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .disabled(!viewModel.canExportPlan)
                .accessibilityIdentifier("schemaCompare.compactExportButton")
            }
        }
    }

    private func staleConfigBanner(detail: String) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(SemanticTokens.warningAccent)
            Text(detail)
                .font(.system(size: 12))
                .foregroundStyle(SemanticTokens.primaryText)
            Spacer()
            Button("重新采集快照") {
                Task { await viewModel.captureAndCompare() }
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.small)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
        .background(SemanticTokens.bannerWarningSurface)
        .overlay(alignment: .bottom) {
            Rectangle().fill(SemanticTokens.bannerWarningBorder).frame(height: 1)
        }
        .accessibilityIdentifier("schemaCompare.staleConfigBanner")
    }

    private var safetyGuardBanner: some View {
        HStack(spacing: 6) {
            Image(systemName: "shield.lefthalf.filled")
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.warningAccent)
            Text("安全护栏生效（Protected / ReadOnlyGuard）：当前比较快照与迁移计划仅驻留内存，绝不自动写入本地历史库；仅支持 PlanOnly 导出 SQL。")
                .font(.system(size: 11.5))
                .foregroundStyle(SemanticTokens.secondaryText)
            Spacer()
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 5)
        .background(SemanticTokens.bannerInfoSurface)
        .overlay(alignment: .bottom) {
            Rectangle().fill(SemanticTokens.bannerInfoBorder).frame(height: 1)
        }
        .accessibilityIdentifier("schemaCompare.safetyGuardBanner")
    }

    private func statusNotificationBanner(message: String, isWarning: Bool) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: isWarning ? "arrow.triangle.2.circlepath.circle.fill" : "checkmark.circle.fill")
                .foregroundStyle(isWarning ? SemanticTokens.warningAccent : SemanticTokens.successAccent)
            Text(message)
                .font(.system(size: 12))
                .foregroundStyle(SemanticTokens.primaryText)
            Spacer()
            Button("关闭") { viewModel.statusBanner = nil }
                .buttonStyle(.plain)
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.secondaryText)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 5)
        .background(isWarning ? SemanticTokens.bannerWarningSurface : SemanticTokens.bannerSuccessSurface)
        .overlay(alignment: .bottom) {
            Rectangle()
                .fill(isWarning ? SemanticTokens.bannerWarningBorder : SemanticTokens.bannerSuccessBorder)
                .frame(height: 1)
        }
    }

    private func errorNotificationBanner(message: String) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "xmark.octagon.fill")
                .foregroundStyle(SemanticTokens.dangerAccent)
            Text(message)
                .font(.system(size: 12))
                .foregroundStyle(SemanticTokens.primaryText)
            Spacer()
            Button("关闭") { viewModel.errorMessage = nil }
                .buttonStyle(.plain)
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.secondaryText)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
        .background(SemanticTokens.bannerDangerSurface)
        .overlay(alignment: .bottom) {
            Rectangle().fill(SemanticTokens.bannerDangerBorder).frame(height: 1)
        }
    }

    private func scopeFallback(database: String, schema: String) -> String {
        if !schema.isEmpty { return "\(database).\(schema)" }
        return database.isEmpty ? "未指定库" : database
    }

    private var directionAccessibilitySummary: String {
        let src = viewModel.desiredSnapshot?.display.connectionName ?? viewModel.desiredProfile?.name ?? "未选源端"
        let dst = viewModel.targetSnapshot?.display.connectionName ?? viewModel.targetProfile?.name ?? "未选目标端"
        return AccessibilityHelpers.schemaCompareDirectionDescription(desiredName: src, targetName: dst)
    }
}

private struct SchemaCompareEndpointHeaderCard: View {
    let roleTitle: String
    let snapshot: AppDatabaseSchemaSnapshot?
    let profile: AppConnectionProfile?
    let fallbackScope: String
    let isTargetSide: Bool
    let onTap: () -> Void

    var body: some View {
        let displayTag = snapshot?.display.environmentTag ?? profile?.environmentTag
        let displaySafety = snapshot?.display.safetyProfile ?? profile?.safetyProfile ?? .standard
        let connName = snapshot?.display.connectionName ?? profile?.name ?? "未选择连接"
        let scopeText = snapshot?.endpoint.scopeDisplayName ?? fallbackScope

        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                Text(roleTitle)
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(isTargetSide ? SemanticTokens.warningAccent : SemanticTokens.secondaryText)
                if let tag = displayTag {
                    EnvironmentBadge(tag: tag, safetyProfile: displaySafety, isDemoData: false)
                }
            }
            HStack(spacing: 5) {
                Text(connName)
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(SemanticTokens.primaryText)
                    .lineLimit(1)
                Text("·")
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Text(scopeText)
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(1)
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .stroke(
                    isTargetSide ? SemanticTokens.bannerWarningBorder : SemanticTokens.borderSubtle,
                    lineWidth: 1
                )
        )
        .onTapGesture(perform: onTap)
        .accessibilityLabel("\(roleTitle)：\(connName)，库 \(scopeText)")
    }
}
