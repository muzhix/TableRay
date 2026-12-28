import SwiftUI

/// Honest state view covering empty table, permission denied, disconnected, and refresh-overlay banners.
public struct StateBannerView: View {
    public let state: GridDisplayState
    public let primaryActionTitle: String?
    public let onPrimaryAction: (() -> Void)?
    public let onRetry: () -> Void

    public init(
        state: GridDisplayState,
        primaryActionTitle: String? = nil,
        onPrimaryAction: (() -> Void)? = nil,
        onRetry: @escaping () -> Void
    ) {
        self.state = state
        self.primaryActionTitle = primaryActionTitle
        self.onPrimaryAction = onPrimaryAction
        self.onRetry = onRetry
    }

    public var body: some View {
        switch state {
        case .normal:
            EmptyView()
        case .loadingRetainingPrevious:
            HStack(spacing: SemanticTokens.spacingSM) {
                ProgressView()
                    .controlSize(.small)
                Text("上次结果（刷新中）")
                    .font(.caption.weight(.medium))
                    .foregroundStyle(SemanticTokens.primaryText)
                Spacer()
            }
            .padding(.horizontal, SemanticTokens.spacingMD)
            .padding(.vertical, 6)
            .background(SemanticTokens.warningAccent.opacity(0.14))
        case let .truncated(rowsRead):
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "exclamationmark.circle.fill")
                    .foregroundStyle(SemanticTokens.warningAccent)
                Text("已读取 \(rowsRead.formatted()) 行，结果不完整")
                    .font(.caption.weight(.medium))
                Spacer()
            }
            .padding(.horizontal, SemanticTokens.spacingMD)
            .padding(.vertical, 6)
            .background(SemanticTokens.warningAccent.opacity(0.12))
        case .empty:
            centeredPlaceholder(
                symbol: "tray",
                title: "表为空（0 行）",
                detail: "列定义已完整返回，当前对象不含任何数据行。",
                actionTitle: "刷新"
            )
        case let .permissionDenied(detail):
            centeredPlaceholder(
                symbol: "lock.shield.fill",
                title: "当前账号无权查看该对象",
                detail: detail,
                actionTitle: "重新检查"
            )
        case let .disconnected(detail):
            centeredPlaceholder(
                symbol: "bolt.horizontal.circle.fill",
                title: "连接已断开（点击手动重连）",
                detail: detail,
                actionTitle: "手动重连"
            )
        }
    }

    private func centeredPlaceholder(
        symbol: String,
        title: String,
        detail: String,
        actionTitle: String
    ) -> some View {
        VStack(spacing: SemanticTokens.spacingMD) {
            Image(systemName: symbol)
                .font(.system(size: 32))
                .foregroundStyle(SemanticTokens.secondaryText)
            Text(title)
                .font(.headline)
            Text(detail)
                .font(.callout)
                .foregroundStyle(SemanticTokens.secondaryText)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 420)
            HStack(spacing: SemanticTokens.spacingSM) {
                if let primaryActionTitle, let onPrimaryAction, case .empty = state {
                    Button(primaryActionTitle, action: onPrimaryAction)
                        .buttonStyle(.borderedProminent)
                }
                Button(actionTitle, action: onRetry)
                    .buttonStyle(.bordered)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(32)
    }
}
