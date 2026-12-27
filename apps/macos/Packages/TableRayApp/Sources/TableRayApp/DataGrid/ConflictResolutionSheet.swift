import SwiftUI

/// Three-value concurrency conflict review sheet (`ADR-0001`, `DESIGN.md §5.1`).
///
/// Default focused action is strictly 「返回修改」 (preserving local draft);
/// never pre-selects or offers a silent force-overwrite button.
public struct ConflictResolutionSheet: View {
    public let tableName: String
    public let conflicts: [AppConflictRecord]
    public let onReturnToEdit: () -> Void
    public let onDiscardAndRefresh: () -> Void

    public init(
        tableName: String,
        conflicts: [AppConflictRecord],
        onReturnToEdit: @escaping () -> Void,
        onDiscardAndRefresh: @escaping () -> Void
    ) {
        self.tableName = tableName
        self.conflicts = conflicts
        self.onReturnToEdit = onReturnToEdit
        self.onDiscardAndRefresh = onDiscardAndRefresh
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.title2)
                    .foregroundStyle(SemanticTokens.dangerAccent)
                VStack(alignment: .leading, spacing: 2) {
                    Text("检测到 \(conflicts.count) 处并发冲突，整批变更已回滚")
                        .font(.headline)
                    Text("表 \(tableName) 零部分写入；您的本地暂存草稿已完整保留。")
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
            }

            Divider()

            ScrollView {
                LazyVStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
                    ForEach(conflicts) { record in
                        conflictCard(record)
                    }
                }
            }
            .frame(maxHeight: .infinity)

            Divider()

            HStack {
                Button("放弃本地暂存并刷新数据", role: .destructive, action: onDiscardAndRefresh)
                Spacer()
                Button("返回修改", action: onReturnToEdit)
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(SemanticTokens.spacingLG)
        .frame(width: 660, height: 460)
    }

    private func conflictCard(_ record: AppConflictRecord) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Image(systemName: "exclamationmark.circle.fill")
                    .foregroundStyle(SemanticTokens.dangerAccent)
                if record.kind == .rowAlreadyDeleted {
                    Text("记录 \(record.pkSummary) 已被其他会话删除")
                        .font(.callout.weight(.semibold))
                } else {
                    Text("记录 \(record.pkSummary) · 列 \(record.columnName) 已被其他会话修改")
                        .font(.callout.weight(.semibold))
                }
                Spacer()
            }

            if record.kind == .valueChanged {
                Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 4) {
                    GridRow {
                        Text("修改前原值").font(.caption).foregroundStyle(SemanticTokens.tertiaryText)
                        Text("数据库当前值").font(.caption).foregroundStyle(SemanticTokens.dangerAccent)
                        Text("你的拟写值").font(.caption).foregroundStyle(SemanticTokens.environmentDev)
                    }
                    GridRow {
                        valueBox(TypedValueFormatter.gridDisplay(for: record.originalValue).text)
                        valueBox(TypedValueFormatter.gridDisplay(for: record.currentValue).text)
                        valueBox(
                            record.intendedValue.map { TypedValueFormatter.gridDisplay(for: $0).text }
                                ?? "（未改动此列）"
                        )
                    }
                }
            }
        }
        .padding(SemanticTokens.spacingSM)
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 8))
    }

    private func valueBox(_ text: String) -> some View {
        Text(verbatim: text)
            .font(.caption.monospaced())
            .textSelection(.enabled)
            .padding(6)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(SemanticTokens.windowBackground, in: RoundedRectangle(cornerRadius: 4))
    }
}
