import SwiftUI

/// System-alert banner rendered inside `PaginatedTableTabView` when a short-transaction commit
/// succeeded on the server but the follow-up readback failed.
/// Regular staged-draft controls live in `TableBottomFooterView` (`docs/row-commit-transaction-ux-design.md`).
struct TableCommittedReadbackFailedBanner: View {
    let detail: String
    let onRetryRefresh: () -> Void

    var body: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "checkmark.circle.trianglebadge.exclamationmark")
                .foregroundStyle(SemanticTokens.warningAccent)
            Text(detail)
                .font(.caption.weight(.medium))
            Spacer()
            Button("重试只读刷新", action: onRetryRefresh)
                .controlSize(.small)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
        .background(SemanticTokens.warningAccent.opacity(0.12))
    }
}
