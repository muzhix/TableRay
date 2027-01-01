import SwiftUI

/// Container binding `SchemaCompareViewModel` lifecycle to `TableRaySceneID.schemaCompare`
/// and observing `AppRuntime.shared.profileChangeGeneration` for `config_revision` staleness.
public struct SchemaCompareWindowContainer: View {
    @Bindable public var runtime: AppRuntime
    @State private var viewModel: SchemaCompareViewModel

    public init(
        engine: EngineClient,
        keychain: any KeychainStoring,
        runtime: AppRuntime,
        launchPayload: SchemaCompareLaunchPayload
    ) {
        self.runtime = runtime
        _viewModel = State(
            initialValue: SchemaCompareViewModel(
                engine: engine,
                keychain: keychain,
                launchPayload: launchPayload
            )
        )
    }

    public var body: some View {
        SchemaCompareView(viewModel: viewModel)
            .onChange(of: runtime.profileChangeGeneration) { _, _ in
                viewModel.checkConfigRevisionStaleness()
            }
    }
}

/// Dedicated cross-environment Schema Compare workspace (`plan-m5.md §3.5.2`).
/// Supports wide side-by-side split (`>= 1120 pt`) and narrow segmented dual-pane (`< 1120 pt`, covering `1024x700`).
public struct SchemaCompareView: View {
    @Bindable public var viewModel: SchemaCompareViewModel
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(viewModel: SchemaCompareViewModel) {
        self.viewModel = viewModel
    }

    public var body: some View {
        GeometryReader { proxy in
            let isCompact = proxy.size.width < 1120
            VStack(spacing: 0) {
                SchemaCompareHeaderBar(viewModel: viewModel, isCompactWidth: isCompact)
                Divider()
                if viewModel.diff != nil {
                    SchemaCompareFilterBar(viewModel: viewModel, isCompactWidth: isCompact)
                    Divider()
                    compareWorkspaceBody(isCompact: isCompact)
                    Divider()
                    SchemaCompareFooterBar(viewModel: viewModel)
                } else {
                    emptyOnboardingState
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(SemanticTokens.canvasSurface)
        }
        .frame(minWidth: 1024, minHeight: 680)
        .sheet(isPresented: $viewModel.isEndpointSheetPresented) {
            SchemaCompareEndpointSheet(viewModel: viewModel)
        }
        .sheet(item: $viewModel.credentialPrompt) { prompt in
            SchemaCompareCredentialSheet(
                prompt: prompt,
                onCancel: { viewModel.credentialPrompt = nil },
                onSubmit: { dbPass, sshPass in
                    viewModel.submitCredentialPrompt(dbPassword: dbPass, sshPassword: sshPass)
                }
            )
        }
    }

    @ViewBuilder
    private func compareWorkspaceBody(isCompact: Bool) -> some View {
        if isCompact {
            VStack(spacing: 0) {
                HStack {
                    Picker("视图模式", selection: $viewModel.compactPane) {
                        ForEach(SchemaCompareCompactPane.allCases) { pane in
                            Text(pane.rawValue).tag(pane)
                        }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .frame(width: 240)
                    Spacer()
                }
                .padding(.horizontal, SemanticTokens.spacingMD)
                .padding(.vertical, 6)
                .background(SemanticTokens.chromeBarBackground)

                Divider()

                if viewModel.compactPane == .diffTree {
                    SchemaCompareDiffTreeView(
                        viewModel: viewModel,
                        onSelectItemInCompactMode: {
                            AppMotion.perform(reduceMotionOverride: reduceMotion) {
                                viewModel.compactPane = .detailAndScript
                            }
                        }
                    )
                } else {
                    detailVerticalSplit
                }
            }
        } else {
            HSplitView {
                SchemaCompareDiffTreeView(viewModel: viewModel)
                    .frame(minWidth: 320, idealWidth: 390, maxWidth: 520)
                detailVerticalSplit
                    .frame(minWidth: 560, maxWidth: .infinity)
            }
        }
    }

    private var detailVerticalSplit: some View {
        VSplitView {
            SchemaCompareDetailTopView(viewModel: viewModel)
                .frame(minHeight: 190, idealHeight: 250)
            SchemaCompareDetailBottomView(viewModel: viewModel)
                .frame(minHeight: 220, idealHeight: 340)
        }
    }

    private var emptyOnboardingState: some View {
        VStack(spacing: SemanticTokens.spacingMD) {
            Image(systemName: "arrow.left.arrow.right.square")
                .font(.system(size: 38, weight: .light))
                .foregroundStyle(SemanticTokens.interactiveAccent)
            Text("跨环境结构比较（仅生成迁移 SQL）")
                .font(.title3.weight(.semibold))
            Text(
                "选择期望结构（源端）与准备修改（目标端）两个同方言环境，只读采集快照并审查增量、删减、候选改名与未覆盖对象。"
                    + "1.0 固定 PlanOnly，所有导出迁移脚本经人工审阅后在目标环境执行。"
            )
            .font(.callout)
            .foregroundStyle(SemanticTokens.secondaryText)
            .multilineTextAlignment(.center)
            .frame(maxWidth: 500)

            HStack(spacing: SemanticTokens.spacingSM) {
                Button("配置比较双端…") {
                    viewModel.isEndpointSheetPresented = true
                }
                .buttonStyle(.bordered)

                Button("开始采集并比较") {
                    Task { await viewModel.captureAndCompare() }
                }
                .buttonStyle(.borderedProminent)
                .disabled(viewModel.desiredProfile == nil || viewModel.targetProfile == nil || viewModel.isCapturing)
            }
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
