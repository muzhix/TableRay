import SwiftUI

/// Singleton native macOS Settings window (`⌘,`, Connection Center bottom-left gear,
/// Menu Bar "设置…", and `⌘K` Quick Open) (`docs/appearance-and-settings-design.md §3`).
public struct SettingsView: View {
    @Bindable public var preferences: AppPreferencesStore
    @Environment(\.colorScheme) private var colorScheme

    public init(preferences: AppPreferencesStore) {
        self.preferences = preferences
    }

    public var body: some View {
        TabView {
            generalTab
                .tabItem {
                    Label("通用", systemImage: "gearshape")
                }

            editorAndGridTab
                .tabItem {
                    Label("网格与编辑器", systemImage: "tablecells")
                }
        }
        .frame(width: 520, height: 390)
    }

    private var generalTab: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
                AppFormGroupCard(title: "外观") {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(spacing: 14) {
                            ForEach(AppAppearanceMode.allCases) { mode in
                                AppearancePreviewCard(
                                    mode: mode,
                                    isSelected: preferences.appearanceMode == mode,
                                    onSelect: { preferences.appearanceMode = mode }
                                )
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .center)

                        HStack(alignment: .top, spacing: 6) {
                            Image(systemName: "info.circle")
                                .font(.system(size: 11))
                                .foregroundStyle(SemanticTokens.secondaryText)
                                .padding(.top, 1)
                            Text("切换后所有窗口即时生效；应用内图标同步适配明暗，程序坞（Dock）图标始终遵循 macOS 系统外观。")
                                .font(.system(size: 11))
                                .foregroundStyle(SemanticTokens.secondaryText)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }

                AppFormGroupCard(title: "窗口与菜单栏") {
                    VStack(alignment: .leading, spacing: 10) {
                        AppFormRow("菜单栏图标", labelWidth: 96) {
                            Picker("", selection: $preferences.menuBarVisibility) {
                                Text("仅有工作窗口最小化时显示（默认）")
                                    .tag(MenuBarVisibilityPreference.whenMinimized)
                                Text("始终显示")
                                    .tag(MenuBarVisibilityPreference.always)
                                Text("从不显示")
                                    .tag(MenuBarVisibilityPreference.never)
                            }
                            .labelsHidden()
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }

                        Divider()

                        Toggle(isOn: $preferences.hideConnectionCenterOnWorkspaceOpen) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("打开工作窗口后自动隐藏连接中心")
                                    .font(.system(size: 12.5))
                                Text("关闭最后一个工作窗口或按下 ⌘⇧0 时将自动恢复连接中心。")
                                    .font(.system(size: 11))
                                    .foregroundStyle(SemanticTokens.secondaryText)
                            }
                        }
                        .toggleStyle(.switch)
                        .controlSize(.small)
                    }
                }
            }
            .padding(18)
        }
        .background(SemanticTokens.windowBackground)
    }

    private var editorAndGridTab: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
                AppFormGroupCard(title: "数据网格") {
                    VStack(alignment: .leading, spacing: 10) {
                        AppFormRow("行高密度", labelWidth: 96) {
                            Picker("", selection: $preferences.gridRowDensity) {
                                ForEach(GridRowDensity.allCases) { density in
                                    Text(density.displayTitle).tag(density)
                                }
                            }
                            .pickerStyle(.segmented)
                            .labelsHidden()
                        }

                        AppFormRow("网格字号", labelWidth: 96) {
                            Picker("", selection: $preferences.gridFontSize) {
                                ForEach(AppPreferenceDefaults.allowedGridFontSizes, id: \.self) { size in
                                    Text("\(Int(size)) pt").tag(size)
                                }
                            }
                            .labelsHidden()
                            .frame(width: 120, alignment: .leading)
                        }
                    }
                }

                AppFormGroupCard(
                    title: "SQL 编辑器",
                    subtitle: "语法配色随当前明暗外观自动适配"
                ) {
                    VStack(alignment: .leading, spacing: 10) {
                        AppFormRow("默认字号", labelWidth: 96) {
                            Picker("", selection: $preferences.sqlDefaultFontSize) {
                                ForEach(AppPreferenceDefaults.allowedSqlFontSizes, id: \.self) { size in
                                    Text("\(Int(size)) pt").tag(size)
                                }
                            }
                            .labelsHidden()
                            .frame(width: 120, alignment: .leading)
                        }

                        sqlSyntaxPreviewStrip
                    }
                }
            }
            .padding(18)
        }
        .background(SemanticTokens.windowBackground)
    }

    private var sqlSyntaxPreviewStrip: some View {
        let sampleSql = """
        -- 当前明暗外观实时语法预览
        SELECT id, "order_no", 1280 AS amount FROM orders WHERE status = 'PAID';
        """
        return Text(
            RowChangeSqlPreviewFormatter.highlightedSql(
                sampleSql,
                engineKind: .postgres,
                fontSize: preferences.sqlDefaultFontSize
            )
        )
        .id(colorScheme)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background(SemanticTokens.canvasSurface, in: RoundedRectangle(cornerRadius: 7))
        .overlay(
            RoundedRectangle(cornerRadius: 7)
                .strokeBorder(SemanticTokens.borderDefault, lineWidth: 0.75)
        )
    }
}
