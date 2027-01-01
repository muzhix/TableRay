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
public struct SchemaCompareView: View {
    @Bindable public var viewModel: SchemaCompareViewModel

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
                    compareLoadedBody(isCompact: isCompact)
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

    private func compareLoadedBody(isCompact: Bool) -> some View {
        VStack(spacing: SemanticTokens.spacingMD) {
            if let diff = viewModel.diff {
                Text("已采集 \(diff.allItems.count) 项结构差异 · \(diff.renameCandidates.count) 组候选改名（M5-08 详情工作区即将接入）")
                    .font(.callout)
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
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
