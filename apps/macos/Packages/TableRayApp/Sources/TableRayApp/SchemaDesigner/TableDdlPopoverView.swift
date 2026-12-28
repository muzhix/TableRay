import AppKit
import SwiftUI

/// Lightweight click-outside-to-dismiss popover displaying authoritative table DDL with syntax
/// highlighting, full-height line numbers, and compact metadata footer (`docs/schema-views-unification-redesign.md
/// §4`).
public struct TableDdlPopoverView: View {
    public let snapshot: AppTableSchemaSnapshot?
    public let isLoading: Bool
    public let loadError: String?
    public let onRefresh: () -> Void
    public let onOpenInSqlTab: (String) -> Void
    public let onDismiss: () -> Void

    @State private var wordWrap = false
    @State private var didCopyFeedback = false

    public init(
        snapshot: AppTableSchemaSnapshot?,
        isLoading: Bool,
        loadError: String?,
        onRefresh: @escaping () -> Void,
        onOpenInSqlTab: @escaping (String) -> Void,
        onDismiss: @escaping () -> Void
    ) {
        self.snapshot = snapshot
        self.isLoading = isLoading
        self.loadError = loadError
        self.onRefresh = onRefresh
        self.onOpenInSqlTab = onOpenInSqlTab
        self.onDismiss = onDismiss
    }

    public var body: some View {
        VStack(spacing: 0) {
            codeArea
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            Divider()
            footerBar
        }
        .frame(width: 680, height: 400)
        .background(SemanticTokens.textBackground)
    }

    @ViewBuilder
    private var codeArea: some View {
        if let snapshot {
            ReadOnlySqlCodeView(
                text: snapshot.rawDdl,
                dialect: snapshot.dialect,
                fontSize: 13,
                wordWrap: wordWrap,
                onEscape: onDismiss
            )
        } else if isLoading {
            VStack(spacing: 8) {
                ProgressView()
                    .controlSize(.small)
                Text("正在读取建表 DDL…")
                    .font(.system(size: 11.5))
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let loadError {
            VStack(spacing: 8) {
                Image(systemName: "exclamationmark.triangle")
                    .font(.system(size: 18))
                    .foregroundStyle(SemanticTokens.warningAccent)
                Text(loadError)
                    .font(.system(size: 11.5))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 20)
                Button("重试读取", action: onRefresh)
                    .controlSize(.small)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            Text("暂无建表 DDL")
                .font(.system(size: 12))
                .foregroundStyle(SemanticTokens.tertiaryText)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private var footerBar: some View {
        HStack(spacing: 8) {
            actionButtons
            Spacer(minLength: 8)
            metadataSummary
        }
        .padding(.horizontal, 10)
        .frame(height: 32)
        .background(SemanticTokens.subtleSurface)
    }

    private var actionButtons: some View {
        HStack(spacing: 4) {
            Button {
                guard let ddl = snapshot?.rawDdl, !ddl.isEmpty else { return }
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(ddl, forType: .string)
                didCopyFeedback = true
                Task { @MainActor in
                    try? await Task.sleep(for: .seconds(1.5))
                    didCopyFeedback = false
                }
            } label: {
                HStack(spacing: 3) {
                    Image(systemName: didCopyFeedback ? "checkmark" : "doc.on.doc")
                        .font(.system(size: 10.5))
                    Text(didCopyFeedback ? "已复制" : "复制")
                        .font(.system(size: 11))
                }
                .padding(.horizontal, 6)
                .frame(height: 20)
                .foregroundStyle(didCopyFeedback ? SemanticTokens.successAccent : SemanticTokens.secondaryText)
            }
            .buttonStyle(.plain)
            .disabled(snapshot == nil)
            .help("复制建表 DDL")

            Button {
                guard let ddl = snapshot?.rawDdl, !ddl.isEmpty else { return }
                onDismiss()
                onOpenInSqlTab(ddl)
            } label: {
                HStack(spacing: 3) {
                    Image(systemName: "arrow.up.forward.square")
                        .font(.system(size: 10.5))
                    Text("在 SQL 标签打开")
                        .font(.system(size: 11))
                }
                .padding(.horizontal, 6)
                .frame(height: 20)
                .foregroundStyle(SemanticTokens.secondaryText)
            }
            .buttonStyle(.plain)
            .disabled(snapshot == nil)
            .help("发送到新 SQL 标签页（不自动执行）")

            Button {
                wordWrap.toggle()
            } label: {
                Image(systemName: "text.word.spacing")
                    .font(.system(size: 10.5))
                    .frame(width: 22, height: 20)
                    .foregroundStyle(wordWrap ? SemanticTokens.environmentDev : SemanticTokens.secondaryText)
                    .background(
                        wordWrap ? SemanticTokens.environmentDev.opacity(0.14) : Color.clear,
                        in: RoundedRectangle(cornerRadius: 4)
                    )
            }
            .buttonStyle(.plain)
            .help(wordWrap ? "关闭自动换行" : "开启自动换行")

            Button(action: onRefresh) {
                if isLoading {
                    ProgressView()
                        .controlSize(.mini)
                        .scaleEffect(0.7)
                        .frame(width: 22, height: 20)
                } else {
                    Image(systemName: "arrow.clockwise")
                        .font(.system(size: 10.5))
                        .frame(width: 22, height: 20)
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
            }
            .buttonStyle(.plain)
            .disabled(isLoading)
            .help("刷新建表 DDL 快照")
        }
    }

    @ViewBuilder
    private var metadataSummary: some View {
        if let snapshot {
            Text(verbatim: formattedMetadata(for: snapshot))
                .font(.system(size: 11).monospacedDigit())
                .foregroundStyle(SemanticTokens.tertiaryText)
                .lineLimit(1)
                .truncationMode(.middle)
        }
    }

    private func formattedMetadata(for snapshot: AppTableSchemaSnapshot) -> String {
        let dialectPrefix = snapshot.dialect == .mysql84 ? "MySQL" : "PostgreSQL"
        let sourceLabel = snapshot.dialect == .mysql84 ? "SHOW CREATE TABLE" : "规范化 DDL"
        let extra = snapshot.tableMetaCompactSummary
            ?? "\(snapshot.columns.count) 列 · \(snapshot.indexes.count) 索引"
        return [
            "\(dialectPrefix) \(snapshot.dialectVersion)",
            sourceLabel,
            extra,
            "快照 \(snapshot.localCapturedTimeDisplay)",
        ].joined(separator: " · ")
    }
}
