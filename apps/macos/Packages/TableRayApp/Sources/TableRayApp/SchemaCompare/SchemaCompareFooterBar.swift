import SwiftUI

/// Fixed bottom PlanOnly action bar (`plan-m5.md §3.5.2`).
/// Strictly exposes export/copy actions ONLY — zero cross-environment direct execution controls.
public struct SchemaCompareFooterBar: View {
    @Bindable public var viewModel: SchemaCompareViewModel

    public init(viewModel: SchemaCompareViewModel) {
        self.viewModel = viewModel
    }

    public var body: some View {
        let stats = viewModel.selectionStats
        HStack(spacing: SemanticTokens.spacingMD) {
            HStack(spacing: 6) {
                Text("已选 \(stats.totalSelected) 项")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(SemanticTokens.primaryText)
                Text("（新增 \(stats.added) · 修改 \(stats.modified) · 删除 \(stats.deleted) · 改名 \(stats.renamed)）")
                    .font(.system(size: 11.5))
                    .foregroundStyle(SemanticTokens.secondaryText)
                Text("·")
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Text("未处理/未覆盖 \(stats.unhandledOrUncovered) 项")
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(
                        stats.unhandledOrUncovered > 0 ? SemanticTokens.warningAccent : SemanticTokens.secondaryText
                    )
            }
            .lineLimit(1)

            Spacer()

            Button("复制 SQL") {
                viewModel.copyMigrationSqlToClipboard()
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .disabled(!viewModel.canExportPlan)
            .accessibilityIdentifier("schemaCompare.copySqlButton")

            Button("仅导出预检") {
                viewModel.exportPrechecksOnly()
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .disabled(!viewModel.canExportPlan || (viewModel.plan?.prechecks.isEmpty ?? true))
            .accessibilityIdentifier("schemaCompare.exportPrechecksButton")

            Menu {
                Button("导出单文件迁移 SQL (.sql)…") {
                    viewModel.exportMigrationBundle(mode: .singleSqlFile)
                }
                Button("导出完整迁移目录包 (migration.sql / prechecks.sql / report.md)…") {
                    viewModel.exportMigrationBundle(mode: .directoryBundle)
                }
            } label: {
                Label("导出迁移 SQL…", systemImage: "square.and.arrow.up")
                    .font(.system(size: 12, weight: .semibold))
            } primaryAction: {
                viewModel.exportMigrationBundle(mode: .singleSqlFile)
            }
            .menuStyle(.borderedButton)
            .controlSize(.small)
            .tint(SemanticTokens.interactiveAccent)
            .disabled(!viewModel.canExportPlan)
            .keyboardShortcut("e", modifiers: [.command, .shift])
            .help("PlanOnly 原子导出迁移 SQL (⌘⇧E)，绝不直接向目标环境执行")
            .accessibilityIdentifier("schemaCompare.exportMigrationSqlButton")
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 8)
        .background(SemanticTokens.chromeBarBackground)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("schemaCompare.footerActionBar")
    }
}
