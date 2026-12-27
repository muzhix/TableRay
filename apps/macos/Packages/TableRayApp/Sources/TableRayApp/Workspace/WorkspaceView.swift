import SwiftUI

/// Primary single-connection workspace window supporting 1440 / 1280 / 1024 responsive breakpoints.
public struct WorkspaceView: View {
    @Bindable public var store: WorkspaceStore
    public let onToggleLiveSource: () -> Void

    public init(store: WorkspaceStore, onToggleLiveSource: @escaping () -> Void) {
        self.store = store
        self.onToggleLiveSource = onToggleLiveSource
    }

    public var body: some View {
        GeometryReader { geometry in
            let isCompactWidth = geometry.size.width < 1100
            VStack(spacing: 0) {
                headerToolbar(isCompact: isCompactWidth)
                Divider()
                mainBody(isCompact: isCompactWidth)
                Divider()
                bottomStatusBar
            }
            .frame(minWidth: 1024, minHeight: 700)
            .background(SemanticTokens.windowBackground)
        }
        .sheet(isPresented: $store.isQuickOpenPresented) {
            QuickOpenSheet(store: store)
        }
        .task {
            await store.loadCatalog(selectFirstIfEmpty: true)
        }
    }

    private func headerToolbar(isCompact: Bool) -> some View {
        HStack(spacing: SemanticTokens.spacingMD) {
            if let entry = store.activeEntry {
                EnvironmentBadge(
                    tag: entry.environmentTag,
                    safetyProfile: entry.safetyProfile,
                    isDemoData: entry.isDemoData
                )
                Text(entry.disambiguatedTitle)
                    .font(.headline)
                    .lineLimit(1)
            } else {
                Text("TableRay")
                    .font(.headline)
            }

            Spacer()

            if store.isRunInFlight {
                Button {
                    Task { await store.cancelActiveRun() }
                } label: {
                    Label(
                        store.runState == .cancelRequested ? "正在请求停止…" : "停止 (⌘.)",
                        systemImage: "stop.circle.fill"
                    )
                }
                .tint(SemanticTokens.dangerAccent)
            }

            if !isCompact {
                demoStateMenu
            }

            Button {
                onToggleLiveSource()
            } label: {
                Text(store.isDemoSource ? "切至本机 Docker 双库" : "切回离线演示")
            }
            .controlSize(.small)

            Button {
                store.presentQuickOpen()
            } label: {
                Label("快速打开 (⌘K)", systemImage: "magnifyingglass")
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.small)
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, SemanticTokens.spacingSM)
    }

    private var demoStateMenu: some View {
        Menu("状态演示") {
            Button("正常数据") { reloadWithOverride(nil) }
            Button("加载中（保留上次结果）") { reloadWithOverride(.loadingRetainingPrevious) }
            Button("空表（0 行）") { reloadWithOverride(.empty) }
            Button("无权限（Permission）") {
                reloadWithOverride(.permissionDenied(detail: "SELECT command denied to user 'tableray_ro'"))
            }
            Button("连接断开") {
                reloadWithOverride(.disconnected(detail: "Server closed TCP connection"))
            }
            Button("结果截断（10,000 行）") {
                reloadWithOverride(.truncated(rowsRead: 10000))
            }
        }
        .controlSize(.small)
        .disabled(!store.isDemoSource)
    }

    private func mainBody(isCompact: Bool) -> some View {
        HStack(spacing: 0) {
            VStack(spacing: 0) {
                if case .loadingRetainingPrevious = store.displayState {
                    StateBannerView(state: store.displayState) { reloadWithOverride(nil) }
                } else if case .truncated = store.displayState {
                    StateBannerView(state: store.displayState) { reloadWithOverride(nil) }
                }

                switch store.displayState {
                case .empty, .permissionDenied, .disconnected:
                    StateBannerView(state: store.displayState) { reloadWithOverride(nil) }
                case .normal, .loadingRetainingPrevious, .truncated:
                    GridTableViewRepresentable(
                        columns: store.columns,
                        rows: store.rows,
                        selectedRowIndex: store.selectedRowIndex,
                        focusRestoreToken: store.gridFocusRestoreToken,
                        onSelectCell: { row, col in
                            store.selectedRowIndex = row
                            store.selectedColumnIndex = col
                        },
                        onSpacePressed: { _ = store.toggleRowInspector() },
                        onEscapePressed: { _ = store.dismissTopLayer() }
                    )
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)

            if store.isInspectorOpen, !isCompact {
                Divider()
                RowInspectorView(store: store)
            }
        }
    }

    private var bottomStatusBar: some View {
        HStack(spacing: SemanticTokens.spacingMD) {
            Text("状态：\(store.runState.rawValue)")
                .font(.caption)
            Text("已读 \(store.rows.count.formatted()) 行 · \(store.columns.count) 列")
                .font(.caption.monospacedDigit())
            Text(String(format: "首批 %.1f ms", store.firstBatchLatencyMs))
                .font(.caption.monospacedDigit())
            Text("时区：\(store.sessionTz)")
                .font(.caption.monospaced())
            Spacer()
            if let message = store.statusMessage {
                Text(message)
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.warningAccent)
                    .lineLimit(1)
            }
        }
        .foregroundStyle(SemanticTokens.secondaryText)
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 5)
    }

    private func reloadWithOverride(_ overrideState: GridDisplayState?) {
        guard let entry = store.activeEntry else { return }
        Task { await store.openObject(entry, simulatedOverride: overrideState) }
    }
}
