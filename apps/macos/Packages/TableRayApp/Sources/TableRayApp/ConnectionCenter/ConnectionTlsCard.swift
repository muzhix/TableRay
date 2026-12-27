import AppKit
import SwiftUI

/// Explicit 4-tier TLS policy & SSH status rows embedded inside the main connection form group
/// (`DESIGN.md §3.1`, zero silent downgrade).
struct ConnectionTlsRows: View {
    @Binding var tlsMode: ConnectionTlsModeSelection
    @Binding var customCaPem: String?
    @Binding var confirmedRemotePlaintext: Bool
    let host: String
    let onApplyPolicy: () -> Void

    var body: some View {
        ConnectionFormRow("TLS 策略") {
            Picker("TLS 策略", selection: $tlsMode) {
                ForEach(ConnectionTlsModeSelection.allCases) { mode in
                    Text(mode.rawValue).tag(mode)
                }
            }
            .labelsHidden()
            .pickerStyle(.menu)
            .frame(maxWidth: .infinity, alignment: .leading)
            .onChange(of: tlsMode) { _, _ in onApplyPolicy() }
        }

        if tlsMode == .verifyFull || tlsMode == .verifyCa {
            ConnectionFormRow("CA 证书") {
                HStack(spacing: SemanticTokens.spacingSM) {
                    Button {
                        pickCustomCaFile()
                    } label: {
                        Label(
                            customCaPem == nil ? "选择自定义 CA (.pem / .crt)…" : "更换 CA 证书…",
                            systemImage: "doc.badge.plus"
                        )
                    }
                    .controlSize(.small)

                    if customCaPem != nil {
                        Label("已载入", systemImage: "checkmark.circle.fill")
                            .font(.caption)
                            .foregroundStyle(SemanticTokens.successAccent)
                        Button("清除") {
                            customCaPem = nil
                            onApplyPolicy()
                        }
                        .controlSize(.small)
                    }

                    Spacer(minLength: 0)
                }
            }
        }

        if tlsMode == .requiredNoVerify {
            tlsAlertCallout(
                "证书未校验：存在中间人风险，工作窗口标题栏将常驻橙色警示徽标。",
                symbol: "exclamationmark.triangle.fill",
                color: SemanticTokens.warningAccent
            )
            .padding(.leading, ConnectionFormLayout.controlLeadingInset)
        }

        if tlsMode == .disabled, !ConnectionFormHelper.isLocalHost(host) {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingXS) {
                tlsAlertCallout(
                    "目标地址非本机回环，明文传输可能暴露账号凭据与业务数据。",
                    symbol: "lock.open.fill",
                    color: SemanticTokens.dangerAccent
                )
                Toggle(isOn: $confirmedRemotePlaintext) {
                    Text("我已知晓风险，确认向远程主机使用明文传输（标题栏将常驻“明文传输”警示）")
                        .font(.caption)
                }
                .toggleStyle(.checkbox)
            }
            .padding(.leading, ConnectionFormLayout.controlLeadingInset)
        }

        ConnectionFormRow("SSH 隧道") {
            HStack(spacing: 6) {
                Image(systemName: "network.badge.shield.half.filled")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Text("暂未开放（按架构计划于 M4 完成 S5 尖刺后启用）")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Spacer(minLength: 0)
            }
        }
    }

    private func tlsAlertCallout(_ message: String, symbol: String, color: Color) -> some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: symbol)
                .font(.caption)
                .foregroundStyle(color)
            Text(message)
                .font(.caption)
                .foregroundStyle(color)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(color.opacity(0.1), in: RoundedRectangle(cornerRadius: 6))
    }

    private func pickCustomCaFile() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url, let content = try? String(contentsOf: url, encoding: .utf8) {
            customCaPem = content
            onApplyPolicy()
        }
    }
}

enum ConnectionTlsModeSelection: String, CaseIterable, Identifiable {
    case verifyFull = "VerifyFull · 校验证书链与主机名（远程推荐）"
    case verifyCa = "VerifyCA · 校验证书链（跳过主机名）"
    case requiredNoVerify = "RequiredNoVerify · 仅加密，不校验身份"
    case disabled = "Disabled · 明文传输（仅建议本机）"

    var id: String { rawValue }
}
