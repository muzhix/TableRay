import SwiftUI

/// Right-hand schema inspector hosted inside the single window-level inspector slot
/// (`ConnectedWorkspaceView`) when a table tab is in `.structure` or `.indexes` subview mode.
/// Focuses on editable column properties (including dialect-aware charset/collation overrides),
/// read-only table constraints, and a quick button to launch `TablePropertiesEditSheet`.
public struct TableSchemaInspectorView: View {
    public let snapshot: AppTableSchemaSnapshot?
    public let draft: TableSchemaDraftState
    public let canEdit: Bool
    public let selectedColumn: AppColumnSchemaSpec?
    public let selectedAddedColumn: AppDraftAddColumn?
    public let selectedIndex: AppIndexSchemaSpec?
    public let onMutateDraft: ((inout TableSchemaDraftState) -> Void) -> Void
    public let onEditTableProperties: () -> Void
    public let onClose: () -> Void

    public init(
        snapshot: AppTableSchemaSnapshot?,
        draft: TableSchemaDraftState,
        canEdit: Bool,
        selectedColumn: AppColumnSchemaSpec?,
        selectedAddedColumn: AppDraftAddColumn?,
        selectedIndex: AppIndexSchemaSpec?,
        onMutateDraft: @escaping ((inout TableSchemaDraftState) -> Void) -> Void,
        onEditTableProperties: @escaping () -> Void,
        onClose: @escaping () -> Void
    ) {
        self.snapshot = snapshot
        self.draft = draft
        self.canEdit = canEdit
        self.selectedColumn = selectedColumn
        self.selectedAddedColumn = selectedAddedColumn
        self.selectedIndex = selectedIndex
        self.onMutateDraft = onMutateDraft
        self.onEditTableProperties = onEditTableProperties
        self.onClose = onClose
    }

    public var body: some View {
        VStack(spacing: 0) {
            headerBar
            Divider()
            if let snapshot {
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        if selectedColumn != nil || selectedAddedColumn != nil {
                            TableSchemaColumnInspectorForm(
                                snapshot: snapshot,
                                draft: draft,
                                existingColumn: selectedColumn,
                                addedColumn: selectedAddedColumn,
                                canEdit: canEdit,
                                onMutateDraft: onMutateDraft
                            )
                            Divider()
                        }
                        if let idx = selectedIndex {
                            indexDetailSection(idx)
                            Divider()
                        }
                        tableConstraintsSection(snapshot)
                    }
                    .padding(12)
                }
            } else {
                VStack(spacing: 6) {
                    Text("尚未加载表结构快照")
                        .font(.system(size: 11.5))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background(SemanticTokens.subtleSurface)
    }

    private var headerBar: some View {
        HStack(spacing: 6) {
            Image(systemName: "tablecells")
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(SemanticTokens.secondaryText)
            Text("列与表属性")
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(SemanticTokens.primaryText)
            Spacer()
            if snapshot != nil {
                Button(action: onEditTableProperties) {
                    Text("表属性…")
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(SemanticTokens.environmentDev)
                        .padding(.horizontal, 6)
                        .frame(height: 20)
                        .background(
                            SemanticTokens.environmentDev.opacity(0.12),
                            in: RoundedRectangle(cornerRadius: 4)
                        )
                }
                .buttonStyle(.plain)
                .help("打开表级属性编辑弹窗")
            }
            Button(action: onClose) {
                Image(systemName: "xmark")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .help("关闭检查器 (Esc)")
        }
        .padding(.horizontal, 10)
        .frame(height: 30)
        .background(SemanticTokens.chromeBarBackground)
    }

    private func indexDetailSection(_ idx: AppIndexSchemaSpec) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("索引详情")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(SemanticTokens.secondaryText)
            detailRow("名称", idx.name)
            detailRow("类型", idx.kind.rawValue)
            detailRow("算法 / 方法", idx.method)
            detailRow("状态 / 条件", idx.statusDisplay)
            if !idx.keyParts.isEmpty {
                detailRow("键列", idx.keyParts.map(\.displayChip).joined(separator: ", "))
            }
            if !idx.includeColumns.isEmpty {
                detailRow("INCLUDE 覆盖列", idx.includeColumns.joined(separator: ", "))
            }
            if let comment = idx.comment, !comment.isEmpty {
                detailRow("注释", comment)
            }
        }
    }

    private func tableConstraintsSection(_ snapshot: AppTableSchemaSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("表级属性与约束（只读）")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(SemanticTokens.secondaryText)

            if let metaSummary = snapshot.tableMetaCompactSummary {
                detailRow("存储属性", metaSummary)
            }
            if let comment = snapshot.comment, !comment.isEmpty {
                detailRow("表注释", comment)
            }

            foreignKeysGroup(snapshot.foreignKeys)
            checkConstraintsGroup(snapshot.checkConstraints)
            triggersGroup(snapshot.triggers)
            uncoveredGroup(snapshot.uncoveredItems)

            let hasNoExtras = snapshot.foreignKeys.isEmpty
                && snapshot.checkConstraints.isEmpty
                && snapshot.triggers.isEmpty
                && snapshot.uncoveredItems.isEmpty
            if hasNoExtras {
                Text("无额外外键、CHECK 约束或触发器。")
                    .font(.system(size: 11))
                    .foregroundStyle(SemanticTokens.tertiaryText)
            }
        }
    }

    @ViewBuilder
    private func foreignKeysGroup(_ items: [AppForeignKeySpec]) -> some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Text("外键 (\(items.count))")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(SemanticTokens.secondaryText)
                ForEach(items) { foreignKey in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: foreignKey.name)
                            .font(.system(size: 11, weight: .semibold, design: .monospaced))
                        Text(verbatim: "(\(foreignKey.columns.joined(separator: ", "))) \(foreignKey.shortTarget)")
                            .font(.system(size: 10.5, design: .monospaced))
                            .foregroundStyle(SemanticTokens.secondaryText)
                        Text(verbatim: "ON UPDATE \(foreignKey.onUpdate) · ON DELETE \(foreignKey.onDelete)")
                            .font(.system(size: 10))
                            .foregroundStyle(SemanticTokens.tertiaryText)
                    }
                    .padding(6)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 4))
                }
            }
        }
    }

    @ViewBuilder
    private func checkConstraintsGroup(_ items: [AppCheckConstraintSpec]) -> some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Text("CHECK 约束 (\(items.count))")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(SemanticTokens.secondaryText)
                ForEach(items) { chk in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: chk.name)
                            .font(.system(size: 11, weight: .semibold, design: .monospaced))
                        Text(verbatim: chk.expression)
                            .font(.system(size: 10.5, design: .monospaced))
                            .foregroundStyle(SemanticTokens.secondaryText)
                    }
                    .padding(6)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 4))
                }
            }
        }
    }

    @ViewBuilder
    private func triggersGroup(_ items: [AppTriggerSummary]) -> some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Text("触发器 (\(items.count))")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(SemanticTokens.secondaryText)
                ForEach(items) { trig in
                    HStack {
                        Text(verbatim: trig.name)
                            .font(.system(size: 11, design: .monospaced))
                        Spacer()
                        Text(verbatim: "\(trig.timing) \(trig.event)")
                            .font(.system(size: 10, design: .monospaced))
                            .foregroundStyle(SemanticTokens.tertiaryText)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func uncoveredGroup(_ items: [AppUncoveredSchemaItem]) -> some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Text("1.0 未覆盖提示 (\(items.count))")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(SemanticTokens.warningAccent)
                ForEach(items) { item in
                    Text(verbatim: "• [\(item.category)] \(item.name)：\(item.reason)")
                        .font(.system(size: 10.5))
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
            }
        }
    }

    private func detailRow(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(label)
                .font(.system(size: 10))
                .foregroundStyle(SemanticTokens.tertiaryText)
            Text(verbatim: value)
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
                .textSelection(.enabled)
        }
    }
}
