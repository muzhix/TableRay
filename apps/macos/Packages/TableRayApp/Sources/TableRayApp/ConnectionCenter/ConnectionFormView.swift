import AppKit
import SwiftUI

/// Editor form for creating or modifying a single `ConnectionProfile` with 4-tier TLS & orthogonal `SafetyProfile`.
public struct ConnectionFormView: View {
    @Binding public var draft: AppProfileDraft
    @Binding public var passwordInput: String
    public let testResult: AppConnectionTestResult?
    public let isTesting: Bool
    public let onTestConnection: () -> Void
    public let onSave: () -> Void
    public let onConnectNow: () -> Void

    @State private var tlsMode: TlsModeSelection = .verifyFull
    @State private var customCaPem: String?
    @State private var confirmedRemotePlaintext = false

    private enum TlsModeSelection: String, CaseIterable, Identifiable {
        case verifyFull = "VerifyFull（远程默认 · 校验证书链与主机名）"
        case verifyCa = "VerifyCA（校验证书链，跳过主机名）"
        case requiredNoVerify = "RequiredNoVerify（加密但不校验身份）"
        case disabled = "Disabled（明文，仅推荐本机）"

        var id: String { rawValue }
    }

    public init(
        draft: Binding<AppProfileDraft>,
        passwordInput: Binding<String>,
        testResult: AppConnectionTestResult?,
        isTesting: Bool,
        onTestConnection: @escaping () -> Void,
        onSave: @escaping () -> Void,
        onConnectNow: @escaping () -> Void
    ) {
        _draft = draft
        _passwordInput = passwordInput
        self.testResult = testResult
        self.isTesting = isTesting
        self.onTestConnection = onTestConnection
        self.onSave = onSave
        self.onConnectNow = onConnectNow
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
                identitySection
                Divider()
                endpointSection
                Divider()
                securitySection
                if let testResult {
                    testDiagnosticCard(testResult)
                }
                actionBar
            }
            .padding(SemanticTokens.spacingLG)
        }
        .onAppear(perform: syncTlsSelectionFromDraft)
        .onChange(of: draft.connectionId) { _, _ in syncTlsSelectionFromDraft() }
    }

    private var identitySection: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            Text("身份与环境标识")
                .font(.headline)
            HStack(spacing: SemanticTokens.spacingMD) {
                TextField("连接名称（例如：开发 MySQL）", text: $draft.name)
                TextField("分组（例如：核心业务）", text: $draft.groupName)
                    .frame(width: 180)
            }
            HStack(spacing: SemanticTokens.spacingMD) {
                Picker("方言引擎", selection: $draft.dialect) {
                    ForEach(AppDialect.allCases, id: \.self) { dialect in
                        Text(dialect.rawValue).tag(dialect)
                    }
                }
                .onChange(of: draft.dialect) { _, newDialect in
                    if draft.port == 3306 || draft.port == 5432 {
                        draft.port = newDialect == .mysql84 ? 3306 : 5432
                    }
                }

                Picker("环境模板", selection: envTemplateBinding) {
                    Text("开发 (Standard)").tag(EnvironmentTag.dev)
                    Text("测试 (Standard)").tag(EnvironmentTag.test)
                    Text("预发 (Protected)").tag(EnvironmentTag.staging)
                    Text("生产 (Protected)").tag(EnvironmentTag.prod)
                }
            }
            Picker("安全护栏档位（正交于环境标签）", selection: $draft.safetyProfile) {
                ForEach(AppSafetyProfile.allCases, id: \.self) { profile in
                    Text(profile.rawValue).tag(profile)
                }
            }
            .pickerStyle(.segmented)
        }
    }

    private var endpointSection: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            Text("连接地址与凭据（密码独占存 Keychain）")
                .font(.headline)
            HStack(spacing: SemanticTokens.spacingSM) {
                TextField("主机地址", text: $draft.host)
                TextField("端口", value: $draft.port, format: .number)
                    .frame(width: 90)
            }
            HStack(spacing: SemanticTokens.spacingSM) {
                TextField("用户名", text: $draft.username)
                SecureField("密码（写入本机 Keychain，绝不落本地库）", text: $passwordInput)
            }
            HStack(spacing: SemanticTokens.spacingSM) {
                TextField("默认数据库（可选）", text: optionalBinding($draft.defaultDatabase))
                TextField("会话时区（可选，如 UTC）", text: optionalBinding($draft.timezonePolicy))
                    .frame(width: 180)
            }
        }
    }

    private var securitySection: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            Text("传输安全（四档 TLS 策略 · 严禁静默降级）")
                .font(.headline)
            Picker("TLS 策略", selection: $tlsMode) {
                ForEach(TlsModeSelection.allCases) { mode in
                    Text(mode.rawValue).tag(mode)
                }
            }
            .onChange(of: tlsMode) { _, _ in applyTlsSelectionToDraft() }

            if tlsMode == .verifyFull || tlsMode == .verifyCa {
                HStack {
                    Button("选择自定义 CA 证书 (.pem / .crt)") { pickCustomCaFile() }
                    if customCaPem != nil {
                        Text("已载入自定义 CA 证书")
                            .font(.caption)
                            .foregroundStyle(SemanticTokens.successAccent)
                        Button("清除") {
                            customCaPem = nil
                            applyTlsSelectionToDraft()
                        }
                        .controlSize(.small)
                    }
                }
            }

            if tlsMode == .requiredNoVerify {
                Label("警示：证书未校验，存在中间人风险，徽标将常驻警示。", systemImage: "exclamationmark.triangle.fill")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.warningAccent)
            }

            if tlsMode == .disabled, !isLocalHost(draft.host) {
                Toggle(isOn: $confirmedRemotePlaintext) {
                    Label("我确认向远程主机使用明文传输（连接徽标将常驻“明文传输”警示）", systemImage: "lock.open.fill")
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.dangerAccent)
                }
            }

            HStack(spacing: SemanticTokens.spacingXS) {
                Image(systemName: "network.badge.shield.half.filled")
                    .foregroundStyle(SemanticTokens.secondaryText)
                Text("SSH 隧道：不可用（按架构计划于 M4 完成 S5 尖刺后开放）")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
        }
    }

    private func testDiagnosticCard(_ res: AppConnectionTestResult) -> some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingXS) {
            HStack {
                Image(systemName: res.isOk ? "checkmark.circle.fill" : "xmark.octagon.fill")
                    .foregroundStyle(res.isOk ? SemanticTokens.successAccent : SemanticTokens.dangerAccent)
                Text(res.isOk ? "连通性校验通过" : (res.failureKind?.rawValue ?? "连接失败"))
                    .font(.subheadline.weight(.semibold))
            }
            Text(res.summary)
                .font(.caption)
            Text("建议操作：\(res.nextAction)")
                .font(.caption)
                .foregroundStyle(SemanticTokens.secondaryText)
        }
        .padding(SemanticTokens.spacingSM)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 8))
    }

    private var actionBar: some View {
        let remotePlaintextBlocked = tlsMode == .disabled && !isLocalHost(draft.host) && !confirmedRemotePlaintext
        return HStack(spacing: SemanticTokens.spacingSM) {
            Button(action: onTestConnection) {
                if isTesting {
                    ProgressView().controlSize(.small)
                } else {
                    Label("测试连接", systemImage: "antenna.radiowaves.left.and.right")
                }
            }
            .disabled(isTesting || draft.host.isEmpty || draft.username.isEmpty || remotePlaintextBlocked)

            Spacer()

            Button("保存配置", action: onSave)
                .disabled(draft.name.isEmpty || draft.host.isEmpty || draft.username.isEmpty || remotePlaintextBlocked)

            Button("打开工作窗口", action: onConnectNow)
                .buttonStyle(.borderedProminent)
                .disabled(draft.name.isEmpty || draft.host.isEmpty || draft.username.isEmpty || remotePlaintextBlocked)
        }
        .padding(.top, SemanticTokens.spacingSM)
    }

    private var envTemplateBinding: Binding<EnvironmentTag> {
        Binding(
            get: { draft.environmentTag },
            set: { newTag in
                draft.environmentTag = newTag
                if draft.connectionId == nil {
                    draft.safetyProfile = (newTag.tone == .staging || newTag.tone == .prod) ? .protected : .standard
                }
            }
        )
    }

    private func optionalBinding(_ source: Binding<String?>) -> Binding<String> {
        Binding(
            get: { source.wrappedValue ?? "" },
            set: { source.wrappedValue = $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : $0 }
        )
    }

    private func syncTlsSelectionFromDraft() {
        switch draft.tlsPolicy {
        case let .verifyFull(pem):
            tlsMode = .verifyFull
            customCaPem = pem
        case let .verifyCa(pem):
            tlsMode = .verifyCa
            customCaPem = pem
        case .requiredNoVerify:
            tlsMode = .requiredNoVerify
            customCaPem = nil
        case .disabled:
            tlsMode = .disabled
            customCaPem = nil
        }
    }

    private func applyTlsSelectionToDraft() {
        switch tlsMode {
        case .verifyFull: draft.tlsPolicy = .verifyFull(customCaPem: customCaPem)
        case .verifyCa: draft.tlsPolicy = .verifyCa(customCaPem: customCaPem)
        case .requiredNoVerify: draft.tlsPolicy = .requiredNoVerify
        case .disabled: draft.tlsPolicy = .disabled
        }
    }

    private func isLocalHost(_ host: String) -> Bool {
        let lower = host.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return lower == "localhost" || lower == "127.0.0.1" || lower == "::1"
    }

    private func pickCustomCaFile() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url, let content = try? String(contentsOf: url, encoding: .utf8) {
            customCaPem = content
            applyTlsSelectionToDraft()
        }
    }
}
