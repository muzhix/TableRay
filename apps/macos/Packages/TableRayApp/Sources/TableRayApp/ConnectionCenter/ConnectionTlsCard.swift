import AppKit
import SwiftUI

/// Explicit 4-tier TLS policy & SSH status rows embedded inside the main connection form group
/// (`DESIGN.md §3.1`, zero silent downgrade).
struct ConnectionTlsRows: View {
    @Binding var tlsMode: ConnectionTlsModeSelection
    @Binding var customCaPem: String?
    @Binding var confirmedRemotePlaintext: Bool
    @Binding var sshPolicy: AppSshPolicy
    @Binding var sshPasswordInput: String
    let host: String
    let formResetToken: UUID
    let onApplyPolicy: () -> Void

    @State private var sshEnabled = false
    @State private var sshHost = ""
    @State private var sshPortInput = "22"
    @State private var sshUser = ""
    @State private var sshIdentityFile = ""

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
            if sshEnabled {
                tlsAlertCallout(
                    "SSH 隧道加密，隧道内明文：经跳板机加密转发至目标数据库端口，标题栏将标注隧道保护态。",
                    symbol: "network.badge.shield.half.filled",
                    color: SemanticTokens.environmentTest
                )
                .padding(.leading, ConnectionFormLayout.controlLeadingInset)
            } else {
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
        }

        ConnectionFormRow("SSH 隧道") {
            HStack(spacing: SemanticTokens.spacingSM) {
                Toggle("经 OpenSSH 跳板机转发（StrictHostKeyChecking=yes）", isOn: $sshEnabled)
                    .toggleStyle(.checkbox)
                    .font(.caption)
                    .onChange(of: sshEnabled) { _, _ in syncSshToPolicy() }
                Spacer(minLength: 0)
            }
            .onAppear { syncSshFromPolicy() }
            .onChange(of: formResetToken) { _, _ in syncSshFromPolicy() }
        }

        if sshEnabled {
            let sshPortInvalid = ConnectionFormHelper.sanitizePortInput(sshPortInput).port == nil
            let hasStoredSshSecret = sshPolicy.credentialRef != nil && sshPasswordInput.isEmpty

            ConnectionFormRow("跳板机地址", isRequired: true) {
                TextField("bastion.example.com", text: $sshHost)
                    .textFieldStyle(.roundedBorder)
                    .font(.body.monospacedDigit())
                    .onChange(of: sshHost) { _, _ in syncSshToPolicy() }

                ConnectionFormFieldLabel("端口", isRequired: true, isError: sshPortInvalid)
                    .padding(.leading, 4)
                TextField("22", text: sshPortBinding)
                    .textFieldStyle(.roundedBorder)
                    .font(.body.monospacedDigit())
                    .frame(width: ConnectionFormLayout.portFieldWidth)
            }

            ConnectionFormRow("SSH 用户名", isRequired: true) {
                TextField("例如：ops / ubuntu", text: $sshUser)
                    .textFieldStyle(.roundedBorder)
                    .onChange(of: sshUser) { _, _ in syncSshToPolicy() }
            }

            ConnectionFormRow("私钥文件") {
                HStack(spacing: SemanticTokens.spacingSM) {
                    TextField("可选（留空使用 ssh-agent）", text: $sshIdentityFile)
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 12, design: .monospaced))
                        .onChange(of: sshIdentityFile) { _, _ in syncSshToPolicy() }
                    Button("选择…") { pickIdentityFile() }
                        .controlSize(.small)
                }
            }

            ConnectionFormRow("SSH 口令") {
                SecureField(
                    hasStoredSshSecret
                        ? "••••••••（留空保持 Keychain 托管口令）"
                        : "私钥口令或密码（可选，经一次性 SSH_ASKPASS 传递）",
                    text: $sshPasswordInput
                )
                .textFieldStyle(.roundedBorder)

                HStack(spacing: 5) {
                    Image(systemName: hasStoredSshSecret ? "key.fill" : "lock.shield")
                        .font(.caption)
                        .foregroundStyle(
                            hasStoredSshSecret ? SemanticTokens.successAccent : SemanticTokens.secondaryText
                        )
                    Text(hasStoredSshSecret ? "已存于 Keychain" : "独占存 Keychain")
                        .font(.caption)
                        .foregroundStyle(
                            hasStoredSshSecret ? SemanticTokens.primaryText : SemanticTokens.secondaryText
                        )
                        .lineLimit(1)
                }
                .padding(.horizontal, 10)
                .frame(width: ConnectionFormLayout.secondaryFieldWidth, height: 22)
                .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 5))
                .overlay(
                    RoundedRectangle(cornerRadius: 5)
                        .strokeBorder(SemanticTokens.separator.opacity(0.45), lineWidth: 0.75)
                )
            }
        }
    }

    private var sshPortBinding: Binding<String> {
        Binding(
            get: { sshPortInput },
            set: { raw in
                let sanitized = ConnectionFormHelper.sanitizePortInput(raw)
                sshPortInput = sanitized.text
                syncSshToPolicy()
            }
        )
    }

    private func syncSshFromPolicy() {
        switch sshPolicy {
        case .none:
            sshEnabled = false
            sshHost = ""
            sshPortInput = "22"
            sshUser = ""
            sshIdentityFile = ""
        case let .openSsh(bastionHost, bastionPort, bastionUser, identityFile, _):
            sshEnabled = true
            sshHost = bastionHost
            sshPortInput = String(bastionPort)
            sshUser = bastionUser
            sshIdentityFile = identityFile ?? ""
        }
    }

    private func syncSshToPolicy() {
        guard sshEnabled else {
            sshPolicy = .none
            return
        }
        let port = UInt16(sshPortInput.trimmingCharacters(in: .whitespacesAndNewlines)) ?? 22
        let trimmedIdentity = sshIdentityFile.trimmingCharacters(in: .whitespacesAndNewlines)
        sshPolicy = .openSsh(
            bastionHost: sshHost.trimmingCharacters(in: .whitespacesAndNewlines),
            bastionPort: port,
            bastionUser: sshUser.trimmingCharacters(in: .whitespacesAndNewlines),
            identityFile: trimmedIdentity.isEmpty ? nil : trimmedIdentity,
            credentialRef: sshPolicy.credentialRef
        )
    }

    private func pickIdentityFile() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.showsHiddenFiles = true
        if panel.runModal() == .OK, let url = panel.url {
            sshIdentityFile = url.path
            syncSshToPolicy()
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
