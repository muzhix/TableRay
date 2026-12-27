import SwiftUI

/// Read-only `结构` subview nested inside a unique table document tab (`DESIGN.md §4.1`).
/// Evolves into the M4 schema designer while keeping a single unified tab per `ObjectIdentity`.
public struct TableStructureReadonlyView: View {
    public let state: TableTabDocumentState

    public init(state: TableTabDocumentState) {
        self.state = state
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            headerSummary
            Divider()
            if state.columns.isEmpty {
                Text("暂无列结构元数据")
                    .font(.callout)
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                structureHeaderRow
                Divider()
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(state.columns) { column in
                            columnRow(column)
                            Divider().opacity(0.4)
                        }
                    }
                }
            }
        }
        .background(SemanticTokens.textBackground)
    }

    private var headerSummary: some View {
        HStack(spacing: SemanticTokens.spacingMD) {
            let qualified = state.target.schema.map { "\($0).\(state.target.objectName)" }
                ?? state.target.objectName
            Text(verbatim: "\(state.target.database).\(qualified)")
                .font(.system(size: 12, weight: .semibold, design: .monospaced))
            if !state.pkColumns.isEmpty {
                Text(verbatim: "PRIMARY KEY (\(state.pkColumns.joined(separator: ", ")))")
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(SemanticTokens.environmentDev)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(SemanticTokens.environmentDev.opacity(0.12), in: Capsule())
            }
            Spacer()
            Text("只读结构预览（在线结构设计与 DDL 预览将于 M4 开放）")
                .font(.caption)
                .foregroundStyle(SemanticTokens.tertiaryText)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 8)
        .background(SemanticTokens.underPageBackground)
    }

    private var structureHeaderRow: some View {
        HStack(spacing: 12) {
            Text("#").frame(width: 36, alignment: .trailing)
            Text("列名").frame(minWidth: 160, maxWidth: .infinity, alignment: .leading)
            Text("方言类型").frame(width: 180, alignment: .leading)
            Text("可空").frame(width: 72, alignment: .center)
            Text("主键").frame(width: 64, alignment: .center)
        }
        .font(.system(size: 11.5, weight: .semibold))
        .foregroundStyle(SemanticTokens.secondaryText)
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
        .background(SemanticTokens.controlBackground.opacity(0.5))
    }

    private func columnRow(_ col: AppColumnMeta) -> some View {
        let isPrimaryKey = state.pkColumns.contains(col.name)
        return HStack(spacing: 12) {
            Text(verbatim: String(col.ordinal + 1))
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(SemanticTokens.tertiaryText)
                .frame(width: 36, alignment: .trailing)
            Text(verbatim: col.name)
                .font(.system(size: 12, weight: isPrimaryKey ? .semibold : .regular, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
                .frame(minWidth: 160, maxWidth: .infinity, alignment: .leading)
            Text(verbatim: col.dialectType)
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(SemanticTokens.secondaryText)
                .frame(width: 180, alignment: .leading)
            badgeCell(col.nullable ? "NULL" : "NOT NULL", active: !col.nullable, tint: SemanticTokens.secondaryText)
                .frame(width: 72)
            badgeCell(isPrimaryKey ? "PK" : "—", active: isPrimaryKey, tint: SemanticTokens.environmentDev)
                .frame(width: 64)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
    }

    private func badgeCell(_ text: String, active: Bool, tint: Color) -> some View {
        Text(verbatim: text)
            .font(.system(size: 10.5, weight: active ? .semibold : .regular, design: .monospaced))
            .foregroundStyle(active ? tint : SemanticTokens.tertiaryText)
    }
}
