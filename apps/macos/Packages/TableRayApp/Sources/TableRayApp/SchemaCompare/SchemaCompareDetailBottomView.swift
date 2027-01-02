import AppKit
import SwiftUI

/// Right-bottom inspection pane: Migration SQL preview (reusing `ReadOnlySqlCodeView` with user font size & wrap
/// toggle),
/// Read-only Precheck queries (using single-source SQL syntax highlighting & localized severity badges),
/// and Unhandled / Uncovered inventory (`plan-m5.md §3.5.2`).
public struct SchemaCompareDetailBottomView: View {
    @Bindable public var viewModel: SchemaCompareViewModel
    @State private var wordWrap = false
    @State private var preferences = AppRuntime.shared.preferences

    private static let sqlTokenizer = DualDialectSqlTokenizer()

    public init(viewModel: SchemaCompareViewModel) {
        self.viewModel = viewModel
    }

    public var body: some View {
        VStack(spacing: 0) {
            tabHeaderBar
            Divider()
            switch viewModel.bottomTab {
            case .migrationSql:
                migrationSqlTab
            case .prechecks:
                prechecksTab
            case .unhandled:
                unhandledInventoryTab
            }
        }
        .background(SemanticTokens.canvasSurface)
    }
}

private extension SchemaCompareDetailBottomView {
    var tabHeaderBar: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            ForEach(SchemaCompareBottomTab.allCases) { tab in
                let isSelected = viewModel.bottomTab == tab
                Button {
                    viewModel.bottomTab = tab
                } label: {
                    Text(tabTitleWithCount(tab))
                        .font(.system(size: 12, weight: isSelected ? .semibold : .regular).monospacedDigit())
                        .foregroundStyle(isSelected ? SemanticTokens.onAccentForeground : SemanticTokens.primaryText)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(
                            isSelected ? SemanticTokens.interactiveAccent : SemanticTokens.controlSurface,
                            in: RoundedRectangle(cornerRadius: 6)
                        )
                }
                .buttonStyle(.plain)
            }
            Spacer()
            if viewModel.bottomTab == .migrationSql {
                if viewModel.diff?.desiredEndpoint.engineKind == .postgres {
                    Toggle(
                        isOn: Binding(
                            get: { viewModel.pgIndexConcurrently },
                            set: { viewModel.setPgIndexConcurrently($0) }
                        )
                    ) {
                        Text("CONCURRENTLY 建索引")
                            .font(.system(size: 11.5))
                    }
                    .toggleStyle(.checkbox)
                    .help("开启后生成 CREATE INDEX CONCURRENTLY（不可在事务块内执行，失败可能遗留 INVALID 索引）")
                    .accessibilityIdentifier("schemaCompare.pgConcurrentlyToggle")
                }

                Button {
                    wordWrap.toggle()
                } label: {
                    Label(wordWrap ? "已换行" : "自动换行", systemImage: "text.word.spacing")
                        .font(.system(size: 11))
                        .padding(.horizontal, 6)
                        .padding(.vertical, 3)
                        .foregroundStyle(wordWrap ? SemanticTokens.interactiveAccent : SemanticTokens.secondaryText)
                        .background(
                            wordWrap ? SemanticTokens.footerActionTintFill(.controlAccentColor) : Color.clear,
                            in: RoundedRectangle(cornerRadius: 5)
                        )
                }
                .buttonStyle(.plain)
                .help(wordWrap ? "关闭自动换行" : "开启自动换行")
            }
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
        .background(SemanticTokens.chromeBarBackground)
    }

    private func tabTitleWithCount(_ tab: SchemaCompareBottomTab) -> String {
        switch tab {
        case .migrationSql:
            "迁移 SQL 预览 (\(viewModel.plan?.steps.count ?? 0) 步)"
        case .prechecks:
            "前置预检查询 (\(viewModel.plan?.prechecks.count ?? 0))"
        case .unhandled:
            "未处理与未覆盖清单 (\(viewModel.selectionStats.unhandledOrUncovered))"
        }
    }

    @ViewBuilder
    private var migrationSqlTab: some View {
        if let plan = viewModel.plan {
            VStack(spacing: 0) {
                HStack(spacing: 6) {
                    Image(systemName: "info.circle")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.secondaryText)
                    Text(plan.transactionNotice)
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .lineLimit(2)
                    Spacer()
                }
                .padding(.horizontal, SemanticTokens.spacingMD)
                .padding(.vertical, 5)
                .background(SemanticTokens.subtleSurface)
                Divider()
                ReadOnlySqlCodeView(
                    text: plan.renderedSql,
                    dialect: plan.engineKind,
                    fontSize: preferences.sqlDefaultFontSize,
                    wordWrap: wordWrap
                )
                .accessibilityIdentifier("schemaCompare.migrationSqlPreview")
            }
        } else {
            emptyTabHint("当前暂无可预览的迁移 SQL。")
        }
    }

    private var prechecksTab: some View {
        let items = viewModel.plan?.prechecks ?? []
        let dialect = viewModel.plan?.engineKind ?? viewModel.desiredProfile?.engineKind ?? .mysql
        return Group {
            if items.isEmpty {
                emptyTabHint("当前已勾选的迁移步骤无额外高风险前置预检查询。")
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 8) {
                        ForEach(items) { item in
                            precheckCard(item, dialect: dialect)
                        }
                    }
                    .padding(SemanticTokens.spacingMD)
                }
            }
        }
    }

    private func precheckCard(_ item: AppPrecheckItem, dialect: AppEngineKind) -> some View {
        let sevMeta: (label: String, color: Color) = switch item.severity {
        case .info: ("常规核验", SemanticTokens.interactiveAccent)
        case .warning: ("注意核验", SemanticTokens.warningAccent)
        case .critical: ("高危必检", SemanticTokens.dangerAccent)
        }
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Text(sevMeta.label)
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(sevMeta.color)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(SemanticTokens.neutralChipSurface, in: Capsule())
                Text(item.title)
                    .font(.system(size: 12, weight: .semibold))
                Spacer()
                Text(item.targetTable)
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(SemanticTokens.secondaryText)
                Button("复制") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(item.sql, forType: .string)
                }
                .buttonStyle(.bordered)
                .controlSize(.mini)
            }
            Text("预期通过条件：\(item.expectedCondition)")
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.secondaryText)
            Text(highlightedPrecheckSql(item.sql, dialect: dialect))
                .font(.system(size: 11.5, design: .monospaced))
                .textSelection(.enabled)
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 6))
                .overlay(
                    RoundedRectangle(cornerRadius: 6)
                        .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.5)
                )
        }
        .padding(10)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.75)
        )
    }

    private func highlightedPrecheckSql(_ sql: String, dialect: AppEngineKind) -> AttributedString {
        let nsAttr = NSMutableAttributedString(
            string: sql,
            attributes: [.foregroundColor: SemanticTokens.sqlPlainNSColor]
        )
        let output = Self.sqlTokenizer.tokenize(text: sql, dialect: dialect, viewportUTF16Range: nil)
        let totalLen = (sql as NSString).length
        for span in output.spans {
            let range = span.nsRange
            guard range.location >= 0, range.location + range.length <= totalLen else { continue }
            nsAttr.addAttribute(
                .foregroundColor,
                value: SemanticTokens.sqlSyntaxNSColor(for: span.kind),
                range: range
            )
            if span.kind == .unterminated {
                nsAttr.addAttribute(
                    .backgroundColor,
                    value: SemanticTokens.sqlErrorBackgroundNSColor,
                    range: range
                )
            }
        }
        return AttributedString(nsAttr)
    }

    private var unhandledInventoryTab: some View {
        let plan = viewModel.plan
        let diff = viewModel.diff
        let unselected = plan?.unselectedItems ?? []
        let unresolved = plan?.unresolvedRenames ?? []
        let uncovered = plan?.uncoveredItems ?? diff?.unsupportedOrUncovered ?? []
        let gaps = plan?.permissionGaps ?? diff?.permissionGaps ?? []

        return ScrollView {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
                AppInlineCallout(
                    "以下对象或差异未包含在本迁移脚本中，执行后两端结构不保证完全一致。",
                    systemImage: "exclamationmark.triangle.fill",
                    color: SemanticTokens.warningAccent
                )

                inventorySection(title: "1. 用户未勾选差异项", rows: unselected)
                inventorySection(title: "2. 未裁决候选改名", rows: unresolved)
                inventorySection(
                    title: "3. 1.0 未自动覆盖对象",
                    rows: uncovered.map { "[\($0.category)] \($0.name) — \($0.reason)" }
                )
                inventorySection(
                    title: "4. 权限缺口",
                    rows: gaps.map { "[\($0.scopeLabel)] \($0.objectName ?? "*") — \($0.reason)" }
                )
            }
            .padding(SemanticTokens.spacingMD)
        }
    }

    private func inventorySection(title: String, rows: [String]) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack {
                Text("\(title) (\(rows.count))")
                    .font(.system(size: 12, weight: .semibold).monospacedDigit())
                    .foregroundStyle(rows.isEmpty ? SemanticTokens.secondaryText : SemanticTokens.primaryText)
                Spacer()
                if rows.isEmpty {
                    Text("无")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                }
            }
            if !rows.isEmpty {
                ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                    Text("• \(row)")
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .textSelection(.enabled)
                }
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, rows.isEmpty ? 7 : 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.75)
        )
    }

    private func emptyTabHint(_ text: String) -> some View {
        Text(text)
            .font(.callout)
            .foregroundStyle(SemanticTokens.secondaryText)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
