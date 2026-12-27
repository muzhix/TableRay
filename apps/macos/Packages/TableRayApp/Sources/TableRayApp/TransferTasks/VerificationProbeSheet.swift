import SwiftUI

/// Read-only verification probe & manual-clear modal for an open `VerificationItem` (`ADR-0002`).
public struct VerificationProbeSheet: View {
    public let item: AppVerificationItem
    public let probeResult: AppVerificationProbeResult?
    public let isProbing: Bool
    public let probeError: String?
    public let onRunProbe: () -> Void
    public let onConfirmReadbackClear: (String) -> Void
    public let onManualClear: (String) -> Void
    public let onCancel: () -> Void

    @State private var manualReason = ""
    @State private var isManualClearExpanded = false

    public init(
        item: AppVerificationItem,
        probeResult: AppVerificationProbeResult?,
        isProbing: Bool,
        probeError: String?,
        onRunProbe: @escaping () -> Void,
        onConfirmReadbackClear: @escaping (String) -> Void,
        onManualClear: @escaping (String) -> Void,
        onCancel: @escaping () -> Void
    ) {
        self.item = item
        self.probeResult = probeResult
        self.isProbing = isProbing
        self.probeError = probeError
        self.onRunProbe = onRunProbe
        self.onConfirmReadbackClear = onConfirmReadbackClear
        self.onManualClear = onManualClear
        self.onCancel = onCancel
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.title2)
                    .foregroundStyle(SemanticTokens.warningAccent)
                VStack(alignment: .leading, spacing: 2) {
                    Text("提交结果待核实（绝不自动重放）")
                        .font(.headline)
                    Text(verbatim: "\(item.verificationId) · 创建于 \(item.createdAt)")
                        .font(.caption.monospaced())
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
                Spacer()
                Button {
                    onRunProbe()
                } label: {
                    if isProbing {
                        ProgressView().controlSize(.small)
                    } else {
                        Text("一键只读核验比对")
                    }
                }
                .buttonStyle(.borderedProminent)
                .disabled(isProbing)
            }

            Divider()

            if let probeError {
                Text(probeError)
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.dangerAccent)
            }

            if let result = probeResult {
                probeResultSection(result)
            } else {
                Text("点击右上角「一键只读核验比对」，系统将在独立只读会话中按主键回读当前数据库状态，与预期结果逐行比对。")
                    .font(.callout)
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .padding(SemanticTokens.spacingMD)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 8))
            }

            DisclosureGroup("无法连库或已在外部确认？记录原因手动消警", isExpanded: $isManualClearExpanded) {
                VStack(alignment: .leading, spacing: 8) {
                    TextField("请填写人工核验原因（必填）", text: $manualReason)
                        .textFieldStyle(.roundedBorder)
                    HStack {
                        Spacer()
                        Button("记录原因并手动消警") {
                            onManualClear(manualReason)
                        }
                        .disabled(manualReason.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }
                .padding(.top, 6)
            }

            Spacer()
            Divider()

            HStack {
                Spacer()
                Button("稍后处理", role: .cancel, action: onCancel)
                    .keyboardShortcut(.cancelAction)
            }
        }
        .padding(SemanticTokens.spacingLG)
        .frame(width: 620, height: 500)
    }

    private func probeResultSection(_ result: AppVerificationProbeResult) -> some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            HStack(spacing: 8) {
                Image(systemName: verdictSymbol(result.verdict))
                    .foregroundStyle(verdictColor(result.verdict))
                Text(result.summary)
                    .font(.callout.weight(.semibold))
            }
            .padding(SemanticTokens.spacingSM)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(verdictColor(result.verdict).opacity(0.12), in: RoundedRectangle(cornerRadius: 8))

            if !result.rowDetails.isEmpty {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 6) {
                        ForEach(result.rowDetails) { detail in
                            VStack(alignment: .leading, spacing: 2) {
                                Text(detail.note)
                                    .font(.caption.weight(.semibold))
                                if !detail.actualCells.isEmpty {
                                    let cellText = detail.actualCells
                                        .map {
                                            "\($0.columnName)=\(TypedValueFormatter.gridDisplay(for: $0.value).text)"
                                        }
                                        .joined(separator: ", ")
                                    Text("实时值：\(cellText)")
                                        .font(.caption.monospaced())
                                        .foregroundStyle(SemanticTokens.secondaryText)
                                }
                            }
                            .padding(8)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 6))
                        }
                    }
                }
                .frame(maxHeight: 160)
            }

            HStack {
                Spacer()
                Button("确认核验结果并消警解锁") {
                    onConfirmReadbackClear(result.summary)
                }
                .buttonStyle(.borderedProminent)
            }
        }
    }

    private func verdictSymbol(_ verdict: AppVerificationProbeVerdict) -> String {
        switch verdict {
        case .allMatchedCommitted: "checkmark.seal.fill"
        case .stillAtOriginal: "arrow.uturn.backward.circle.fill"
        case .mixedOrNeedsManualCheck: "questionmark.circle.fill"
        }
    }

    private func verdictColor(_ verdict: AppVerificationProbeVerdict) -> Color {
        switch verdict {
        case .allMatchedCommitted: SemanticTokens.successAccent
        case .stillAtOriginal: SemanticTokens.environmentDev
        case .mixedOrNeedsManualCheck: SemanticTokens.warningAccent
        }
    }
}
