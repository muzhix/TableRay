import SwiftUI

/// Fixed bottom PlanOnly action bar (`plan-m5.md §3.5.2`).
/// Strictly exposes export/copy actions ONLY — zero cross-environment direct execution controls.
/// Elevates "导出迁移 SQL…" as the single unmistakable primary CTA of the compare window (`DESIGN.md §5.1`).
public struct SchemaCompareFooterBar: View {
    @Bindable public var viewModel: SchemaCompareViewModel
    public let isCompactWidth: Bool

    public init(viewModel: SchemaCompareViewModel, isCompactWidth: Bool = false) {
        self.viewModel = viewModel
        self.isCompactWidth = isCompactWidth
    }

    public var body: some View {
        let stats = viewModel.selectionStats
        let fullBreakdown =
            "新增 \(stats.added) · 修改 \(stats.modified) · 删除 \(stats.deleted) · 改名 \(stats.renamed)"

        HStack(spacing: isCompactWidth ? SemanticTokens.spacingSM : SemanticTokens.spacingMD) {
            HStack(spacing: 6) {
                Text("已选 \(stats.totalSelected) 项")
                    .font(.system(size: 12, weight: .semibold).monospacedDigit())
                    .foregroundStyle(SemanticTokens.primaryText)
                if !isCompactWidth {
                    Text("（\(fullBreakdown)）")
                        .font(.system(size: 11.5).monospacedDigit())
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
                Text("·")
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Text("未处理/未覆盖 \(stats.unhandledOrUncovered) 项")
                    .font(.system(size: 11.5, weight: .medium).monospacedDigit())
                    .foregroundStyle(
                        stats.unhandledOrUncovered > 0 ? SemanticTokens.warningAccent : SemanticTokens.secondaryText
                    )
            }
            .lineLimit(1)
            .help("已选 \(stats.totalSelected) 项（\(fullBreakdown)）· 未处理/未覆盖 \(stats.unhandledOrUncovered) 项")

            Spacer(minLength: 8)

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

            HStack(spacing: 4) {
                Button {
                    viewModel.exportMigrationBundle(mode: .singleSqlFile)
                } label: {
                    Label("导出迁移 SQL…", systemImage: "square.and.arrow.up")
                        .font(.system(size: 12, weight: .semibold))
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .disabled(!viewModel.canExportPlan)
                .keyboardShortcut("e", modifiers: [.command, .shift])
                .help("PlanOnly 原子导出单文件迁移 SQL (⌘⇧E)，绝不直接向目标环境执行")
                .accessibilityIdentifier("schemaCompare.exportMigrationSqlButton")

                Menu {
                    Button("导出单文件迁移 SQL (.sql)…") {
                        viewModel.exportMigrationBundle(mode: .singleSqlFile)
                    }
                    Button("导出完整迁移目录包 (migration.sql / prechecks.sql / report.md)…") {
                        viewModel.exportMigrationBundle(mode: .directoryBundle)
                    }
                    Divider()
                    Button("仅导出只读前置预检查询 (.sql)…") {
                        viewModel.exportPrechecksOnly()
                    }
                    .disabled(viewModel.plan?.prechecks.isEmpty ?? true)
                } label: {
                    Image(systemName: "ellipsis.circle")
                        .font(.system(size: 12))
                }
                .menuStyle(.borderedButton)
                .controlSize(.small)
                .disabled(!viewModel.canExportPlan)
                .help("更多 PlanOnly 导出格式（单文件 / 完整目录包 / 仅预检）")
                .accessibilityLabel("更多导出格式")
            }
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 8)
        .background(SemanticTokens.chromeBarBackground)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("schemaCompare.footerActionBar")
    }
}
