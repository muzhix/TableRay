import SwiftUI

/// Fixed top direction-lock header bar for the dedicated Schema Compare window (`plan-m5.md §3.5.2`).
/// Keeps both environment badges, direction arrow (`期望结构 -> 准备修改`), and reverse/staleness controls visible,
/// while reserving `.borderedProminent` strictly for the single primary action.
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
            if let warnings = viewModel.plan?.compatibilityWarnings, !warnings.isEmpty {
                compatibilityWarningsBanner(warnings: warnings)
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
        HStack(spacing: isCompactWidth ? 6 : SemanticTokens.spacingSM) {
            SchemaCompareEndpointHeaderCard(
                roleTitle: isCompactWidth ? "源端" : "期望结构（源端）",
                snapshot: viewModel.desiredSnapshot,
                profile: viewModel.desiredProfile,
                fallbackScope: scopeFallback(database: viewModel.desiredDatabase, schema: viewModel.desiredSchema),
                isTargetSide: false,
                isCompactWidth: isCompactWidth,
                onTap: { viewModel.isEndpointSheetPresented = true }
            )
            .layoutPriority(1)

            VStack(spacing: 2) {
                Image(systemName: "arrow.right")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(SemanticTokens.secondaryText)
                Button {
                    viewModel.reverseDirection()
                } label: {
                    if isCompactWidth {
                        Image(systemName: "arrow.left.arrow.right")
                            .font(.system(size: 10.5, weight: .semibold))
                    } else {
                        Label("反转方向", systemImage: "arrow.left.arrow.right")
                            .font(.system(size: 11, weight: .medium))
                    }
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .disabled(viewModel.isCapturing)
                .help("互换期望端与目标端，并清空全部已勾选差异与改名裁决")
                .accessibilityLabel("反转方向")
                .accessibilityIdentifier("schemaCompare.reverseDirectionButton")
            }

            SchemaCompareEndpointHeaderCard(
                roleTitle: isCompactWidth ? "目标端" : "准备修改（目标端）",
                snapshot: viewModel.targetSnapshot,
                profile: viewModel.targetProfile,
                fallbackScope: scopeFallback(database: viewModel.targetDatabase, schema: viewModel.targetSchema),
                isTargetSide: true,
                isCompactWidth: isCompactWidth,
                onTap: { viewModel.isEndpointSheetPresented = true }
            )
            .layoutPriority(1)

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
        let isInitialCapture = viewModel.diff == nil
        return HStack(spacing: 6) {
            Button {
                viewModel.isEndpointSheetPresented = true
            } label: {
                Label(isCompactWidth ? "配置" : "配置双端…", systemImage: "slider.horizontal.3")
                    .font(.system(size: 12))
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .accessibilityIdentifier("schemaCompare.configureEndpointsButton")

            if isInitialCapture {
                captureActionButton
                    .buttonStyle(.borderedProminent)
            } else {
                // Once diff is loaded, FooterBar's "导出迁移 SQL…" is the sole primary CTA (`DESIGN.md §5.1`).
                captureActionButton
                    .buttonStyle(.bordered)
            }
        }
    }

    private var captureActionButton: some View {
        Button {
            Task { await viewModel.captureAndCompare() }
        } label: {
            if viewModel.isCapturing {
                ProgressView().controlSize(.small)
            } else {
                Label(
                    viewModel.desiredSnapshot == nil
                        ? (isCompactWidth ? "比较" : "开始比较")
                        : (isCompactWidth ? "重采" : "重新采集"),
                    systemImage: "arrow.clockwise"
                )
                .font(.system(size: 12, weight: .medium))
            }
        }
        .controlSize(.small)
        .disabled(viewModel.isCapturing || viewModel.desiredProfile == nil || viewModel.targetProfile == nil)
        .accessibilityIdentifier("schemaCompare.captureButton")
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
            Text("安全护栏生效（Protected / ReadOnlyGuard）：本次比较快照与迁移计划仅驻留内存，绝不写入本地历史库；仅支持 PlanOnly 导出 SQL。")
                .font(.system(size: 11.5))
                .foregroundStyle(SemanticTokens.primaryText)
                .lineLimit(2)
            Spacer()
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 5)
        .background(SemanticTokens.bannerWarningSurface)
        .overlay(alignment: .bottom) {
            Rectangle().fill(SemanticTokens.bannerWarningBorder).frame(height: 1)
        }
        .accessibilityIdentifier("schemaCompare.safetyGuardBanner")
    }

    private func compatibilityWarningsBanner(warnings: [String]) -> some View {
        HStack(alignment: .top, spacing: 6) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.warningAccent)
                .padding(.top, 2)
            Text("兼容模式：\(warnings.joined(separator: "；"))")
                .font(.system(size: 11.5))
                .foregroundStyle(SemanticTokens.primaryText)
                .lineLimit(2)
            Spacer()
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 5)
        .background(SemanticTokens.bannerWarningSurface)
        .overlay(alignment: .bottom) {
            Rectangle().fill(SemanticTokens.bannerWarningBorder).frame(height: 1)
        }
        .accessibilityIdentifier("schemaCompare.compatibilityModeBanner")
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
    let isCompactWidth: Bool
    let onTap: () -> Void

    @State private var isHovering = false

    var body: some View {
        let displayTag = snapshot?.display.environmentTag ?? profile?.environmentTag
        let displaySafety = snapshot?.display.safetyProfile ?? profile?.safetyProfile ?? .standard
        let connName = snapshot?.display.connectionName ?? profile?.name ?? "未选择连接"
        let scopeText = snapshot?.endpoint.scopeDisplayName ?? fallbackScope
        let borderColor: Color = if isTargetSide, let tag = displayTag {
            displaySafety == .protected
                ? SemanticTokens.bannerWarningBorder
                : SemanticTokens.environmentTintBorder(for: tag.tone)
        } else {
            SemanticTokens.borderSubtle
        }

        Button(action: onTap) {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(roleTitle)
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(isTargetSide ? SemanticTokens.primaryText : SemanticTokens.secondaryText)
                        .lineLimit(1)
                    if let tag = displayTag {
                        EnvironmentBadge(tag: tag, safetyProfile: displaySafety, isDemoData: false)
                    }
                }
                HStack(spacing: 5) {
                    Text(connName)
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(SemanticTokens.primaryText)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Text("·")
                        .foregroundStyle(SemanticTokens.tertiaryText)
                    Text(scopeText)
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
            .padding(.horizontal, isCompactWidth ? 8 : 10)
            .padding(.vertical, 6)
            .background(
                isHovering ? SemanticTokens.elevatedCardHoverSurface : SemanticTokens.elevatedCardSurface,
                in: RoundedRectangle(cornerRadius: 8)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 8)
                    .strokeBorder(borderColor, lineWidth: isTargetSide && displayTag != nil ? 1 : 0.75)
            )
            .contentShape(RoundedRectangle(cornerRadius: 8))
        }
        .buttonStyle(.plain)
        .onHover { isHovering = $0 }
        .help("\(roleTitle)：\(connName) · \(scopeText)（点击修改比较双端）")
        .accessibilityLabel("\(roleTitle)：\(connName)，库 \(scopeText)")
    }
}
