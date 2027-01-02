import SwiftUI

/// Compatibility-mode / read-only-fallback capsule displayed in the workspace toolbar
/// whenever the connected database session is degraded (`Tier 2` / `Tier 3`, `ADR-0014`, `DESIGN.md §3.1`).
public struct WorkspaceCompatibilityModeCapsule: View {
    public let capabilityMatrix: AppCapabilityMatrix

    @State private var isPopoverPresented = false

    public init(capabilityMatrix: AppCapabilityMatrix) {
        self.capabilityMatrix = capabilityMatrix
    }

    private var accentColor: Color {
        capabilityMatrix.supportTier == .tier3ReadOnlyFallback
            ? SemanticTokens.warningAccent
            : SemanticTokens.interactiveAccent
    }

    private var fillColor: Color {
        capabilityMatrix.supportTier == .tier3ReadOnlyFallback
            ? SemanticTokens.bannerWarningSurface
            : SemanticTokens.bannerInfoSurface
    }

    private var borderColor: Color {
        capabilityMatrix.supportTier == .tier3ReadOnlyFallback
            ? SemanticTokens.bannerWarningBorder
            : SemanticTokens.bannerInfoBorder
    }

    public var body: some View {
        Button {
            isPopoverPresented.toggle()
        } label: {
            HStack(spacing: 4) {
                Image(systemName: capabilityMatrix.supportTier.symbolName)
                    .font(.system(size: 10, weight: .semibold))
                Text(capabilityMatrix.supportTier.rawValue)
                    .font(.system(size: 11, weight: .semibold))
            }
            .foregroundStyle(accentColor)
            .padding(.horizontal, 8)
            .frame(height: 26)
            .background(SemanticTokens.elevatedCardSurface, in: Capsule())
            .background(fillColor, in: Capsule())
            .overlay(
                Capsule()
                    .strokeBorder(borderColor, lineWidth: 0.75)
            )
        }
        .buttonStyle(.plain)
        .popover(isPresented: $isPopoverPresented, arrowEdge: .bottom) {
            WorkspaceCompatibilityModePopover(capabilityMatrix: capabilityMatrix)
        }
        .help("点击查看服务端版本支持等级、降级原因与能力受限详情")
        .accessibilityLabel("服务端支持等级：\(capabilityMatrix.supportTier.rawValue)")
        .accessibilityIdentifier("workspace.compatibilityModeCapsule")
    }
}

/// L3 popover detailing `serverVersion`, `serverFlavor`, `supportTier`, `degradedReasons`,
/// and exact capability restrictions (`plan-multi-engine-phase1.md §3.6.2`).
struct WorkspaceCompatibilityModePopover: View {
    let capabilityMatrix: AppCapabilityMatrix

    private var capabilityRows: [(label: String, level: AppCapabilityLevel)] {
        [
            ("数据浏览", capabilityMatrix.browseData),
            ("SQL 查询", capabilityMatrix.executeQuery),
            ("行级编辑", capabilityMatrix.rowEdit),
            ("单表结构 DDL", capabilityMatrix.singleTableDdl),
            ("跨环境比较", capabilityMatrix.crossEnvCompare),
            ("数据导出", capabilityMatrix.exportData),
            ("数据导入", capabilityMatrix.importData),
        ]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            HStack(spacing: 6) {
                Image(systemName: capabilityMatrix.supportTier.symbolName)
                    .foregroundStyle(SemanticTokens.warningAccent)
                Text(capabilityMatrix.supportTier.badgeLabel)
                    .font(.headline)
                    .foregroundStyle(SemanticTokens.primaryText)
                Spacer()
                Text(verbatim: "\(capabilityMatrix.serverFlavorLabel) \(capabilityMatrix.serverVersion)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(SemanticTokens.neutralChipSurface, in: Capsule())
            }

            if !capabilityMatrix.degradedReasons.isEmpty {
                Divider()
                VStack(alignment: .leading, spacing: 4) {
                    Text("降级原因")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(SemanticTokens.secondaryText)
                    ForEach(capabilityMatrix.degradedReasons, id: \.self) { reason in
                        HStack(alignment: .top, spacing: 5) {
                            Image(systemName: "info.circle.fill")
                                .font(.system(size: 10))
                                .foregroundStyle(SemanticTokens.warningAccent)
                                .padding(.top, 2)
                            Text(reason)
                                .font(.caption)
                                .foregroundStyle(SemanticTokens.primaryText)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }

            Divider()

            VStack(alignment: .leading, spacing: 5) {
                Text("当前会话能力矩阵")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(SemanticTokens.secondaryText)
                ForEach(capabilityRows, id: \.label) { row in
                    VStack(alignment: .leading, spacing: 2) {
                        HStack {
                            Text(row.label)
                                .font(.caption)
                                .foregroundStyle(SemanticTokens.primaryText)
                            Spacer()
                            Text(row.level.displayLabel)
                                .font(.caption2.weight(.medium))
                                .foregroundStyle(levelColor(row.level))
                                .padding(.horizontal, 6)
                                .padding(.vertical, 1.5)
                                .background(SemanticTokens.neutralChipSurface, in: Capsule())
                        }
                        if let reason = row.level.unavailableReason {
                            Text(reason)
                                .font(.caption2)
                                .foregroundStyle(SemanticTokens.secondaryText)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
        }
        .padding(SemanticTokens.spacingMD)
        .frame(width: 360)
        .background(SemanticTokens.floatingOverlaySurface)
    }

    private func levelColor(_ level: AppCapabilityLevel) -> Color {
        switch level {
        case .verifiable, .executable:
            SemanticTokens.successAccent
        case .planOnly, .readOnly:
            SemanticTokens.warningAccent
        case .unavailable:
            SemanticTokens.dangerAccent
        }
    }
}
