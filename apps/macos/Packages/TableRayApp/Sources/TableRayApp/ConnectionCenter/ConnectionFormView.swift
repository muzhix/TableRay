import AppKit
import SwiftUI

/// Editor form for creating or modifying a single `ConnectionProfile` with 4-tier TLS & orthogonal `SafetyProfile`.
public struct ConnectionFormView: View {
    @Binding public var draft: AppProfileDraft
    @Binding public var passwordInput: String
    public let isCreatingNew: Bool
    public let configRevision: UInt64?
    public let formResetToken: UUID
    public let showCancelNew: Bool
    public let testResult: AppConnectionTestResult?
    public let isTesting: Bool
    public let onCancelNew: () -> Void
    public let onReturnToWelcome: () -> Void
    public let onTestConnection: () -> Void
    public let onSave: () -> Void
    public let onConnectNow: () -> Void

    @State private var tlsMode: ConnectionTlsModeSelection = .verifyFull
    @State private var customCaPem: String?
    @State private var confirmedRemotePlaintext = false
    @State private var portInput = ""

    public init(
        draft: Binding<AppProfileDraft>,
        passwordInput: Binding<String>,
        isCreatingNew: Bool = true,
        configRevision: UInt64? = nil,
        formResetToken: UUID = UUID(),
        showCancelNew: Bool = false,
        testResult: AppConnectionTestResult?,
        isTesting: Bool,
        onCancelNew: @escaping () -> Void = {},
        onReturnToWelcome: @escaping () -> Void = {},
        onTestConnection: @escaping () -> Void,
        onSave: @escaping () -> Void,
        onConnectNow: @escaping () -> Void
    ) {
        _draft = draft
        _passwordInput = passwordInput
        self.isCreatingNew = isCreatingNew
        self.configRevision = configRevision
        self.formResetToken = formResetToken
        self.showCancelNew = showCancelNew
        self.testResult = testResult
        self.isTesting = isTesting
        self.onCancelNew = onCancelNew
        self.onReturnToWelcome = onReturnToWelcome
        self.onTestConnection = onTestConnection
        self.onSave = onSave
        self.onConnectNow = onConnectNow
    }

    public var body: some View {
        VStack(spacing: 0) {
            ConnectionFormHeader(
                isCreatingNew: isCreatingNew,
                configRevision: configRevision,
                draft: draft,
                showCancelNew: showCancelNew,
                onCancelNew: onCancelNew,
                onReturnToWelcome: onReturnToWelcome
            )
            Divider()

            ScrollView {
                HStack(spacing: 0) {
                    Spacer(minLength: 0)
                    VStack(alignment: .leading, spacing: SemanticTokens.spacingLG) {
                        identityCard
                        endpointCard
                        ConnectionTlsCard(
                            tlsMode: $tlsMode,
                            customCaPem: $customCaPem,
                            confirmedRemotePlaintext: $confirmedRemotePlaintext,
                            host: draft.host,
                            onApplyPolicy: applyTlsSelectionToDraft
                        )
                        if let testResult {
                            ConnectionTestResultBanner(result: testResult)
                        }
                    }
                    .frame(maxWidth: 680, alignment: .leading)
                    .padding(.horizontal, 24)
                    .padding(.vertical, 20)
                    Spacer(minLength: 0)
                }
            }
            .background(SemanticTokens.windowBackground)

            Divider()
            actionBar
        }
        .onAppear(perform: syncLocalFormState)
        .onChange(of: formResetToken) { _, _ in syncLocalFormState() }
        .onChange(of: draft.port) { _, newPort in
            if ConnectionFormHelper.sanitizePortInput(portInput).port != newPort {
                portInput = String(newPort)
            }
        }
    }
}

private extension ConnectionFormView {
    var identityCard: some View {
        ConnectionFormCard(
            title: "身份与环境标识",
            subtitle: "展示在窗口标题栏与 ⌘K 快速打开",
            systemImage: "person.text.rectangle"
        ) {
            HStack(alignment: .top, spacing: SemanticTokens.spacingMD) {
                ConnectionLabeledField("连接名称", isRequired: true) {
                    TextField("例如：本地开发 MySQL", text: $draft.name)
                        .textFieldStyle(.roundedBorder)
                }
                ConnectionLabeledField("所属分组") {
                    TextField("默认分组", text: $draft.groupName)
                        .textFieldStyle(.roundedBorder)
                }
                .frame(width: 190)
            }

            HStack(alignment: .top, spacing: SemanticTokens.spacingMD) {
                ConnectionLabeledField("数据库方言") {
                    Picker("数据库方言", selection: $draft.dialect) {
                        ForEach(AppDialect.allCases, id: \.self) { dialect in
                            Text(dialect.rawValue).tag(dialect)
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.segmented)
                    .onChange(of: draft.dialect) { _, newDialect in
                        if draft.port == 3306 || draft.port == 5432 {
                            draft.port = newDialect == .mysql84 ? 3306 : 5432
                        }
                    }
                }

                ConnectionLabeledField("环境标签") {
                    Picker("环境标签", selection: envToneBinding) {
                        ForEach(EnvironmentTone.allCases, id: \.self) { tone in
                            let tag = ConnectionFormHelper.environmentTag(for: tone)
                            Label(tag.name, systemImage: tag.symbolName).tag(tone)
                        }
                    }
                    .labelsHidden()
                    .frame(maxWidth: .infinity)
                }
                .frame(width: 190)
            }

            ConnectionLabeledField(
                "安全护栏档位",
                caption: "与环境标签正交：受保护环境提交前需输入库名二次确认；只读护栏阻断一切写入"
            ) {
                Picker("安全护栏档位", selection: $draft.safetyProfile) {
                    ForEach(AppSafetyProfile.allCases, id: \.self) { profile in
                        Text(profile.rawValue).tag(profile)
                    }
                }
                .labelsHidden()
                .pickerStyle(.segmented)
            }
        }
    }

    var endpointCard: some View {
        let portInvalid = parsedPort == nil
        return ConnectionFormCard(
            title: "连接地址与凭据",
            subtitle: "密码独占存入本机 Keychain，绝不落本地库",
            systemImage: "network"
        ) {
            HStack(alignment: .top, spacing: SemanticTokens.spacingMD) {
                ConnectionLabeledField("主机地址", isRequired: true) {
                    TextField("127.0.0.1 或 db.example.internal", text: $draft.host)
                        .textFieldStyle(.roundedBorder)
                        .font(.body.monospacedDigit())
                }
                ConnectionLabeledField(
                    "端口",
                    isRequired: true,
                    caption: portInvalid ? "请输入 1 – 65535" : nil,
                    isError: portInvalid
                ) {
                    TextField(draft.dialect == .mysql84 ? "3306" : "5432", text: portInputBinding)
                        .textFieldStyle(.roundedBorder)
                        .font(.body.monospacedDigit())
                }
                .frame(width: 120)
            }

            HStack(alignment: .top, spacing: SemanticTokens.spacingMD) {
                ConnectionLabeledField("用户名", isRequired: true) {
                    TextField("例如：tableray_ro", text: $draft.username)
                        .textFieldStyle(.roundedBorder)
                }
                let hasStoredSecret = draft.credentialRef != nil && passwordInput.isEmpty
                ConnectionLabeledField(
                    "密码",
                    caption: hasStoredSecret ? "已保存于本机 Keychain（留空保持不变，输入新密码可覆盖）" : nil
                ) {
                    SecureField(
                        hasStoredSecret ? "••••••••（已保存于本机 Keychain）" : "写入本机 Keychain，绝不落本地库",
                        text: $passwordInput
                    )
                    .textFieldStyle(.roundedBorder)
                }
            }

            HStack(alignment: .top, spacing: SemanticTokens.spacingMD) {
                ConnectionLabeledField("默认数据库") {
                    TextField("可选，连接后优先定位的库名", text: optionalBinding($draft.defaultDatabase))
                        .textFieldStyle(.roundedBorder)
                }
                ConnectionLabeledField("会话时区") {
                    TextField("可选，如 UTC / +08:00", text: optionalBinding($draft.timezonePolicy))
                        .textFieldStyle(.roundedBorder)
                }
                .frame(width: 190)
            }
        }
    }

    var actionBar: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Button(action: onTestConnection) {
                if isTesting {
                    HStack(spacing: SemanticTokens.spacingXS) {
                        ProgressView().controlSize(.small)
                        Text("测试中…")
                    }
                } else {
                    Label("测试连接", systemImage: "antenna.radiowaves.left.and.right")
                }
            }
            .disabled(isTesting || !canProbeConnection)

            if let hint = validationHint {
                Text(hint)
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(1)
            }

            Spacer(minLength: SemanticTokens.spacingSM)

            Button("保存配置", action: onSave)
                .disabled(!canSaveOrConnect)

            Button("打开工作窗口", action: onConnectNow)
                .buttonStyle(.borderedProminent)
                .disabled(!canSaveOrConnect)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, SemanticTokens.spacingMD)
        .background(SemanticTokens.windowBackground)
    }

    var parsedPort: UInt16? {
        ConnectionFormHelper.sanitizePortInput(portInput).port
    }

    var remotePlaintextBlocked: Bool {
        tlsMode == .disabled && !ConnectionFormHelper.isLocalHost(draft.host) && !confirmedRemotePlaintext
    }

    var canProbeConnection: Bool {
        !draft.host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && parsedPort != nil
            && !draft.username.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && !remotePlaintextBlocked
    }

    var canSaveOrConnect: Bool {
        !draft.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && canProbeConnection
    }

    var validationHint: String? {
        if parsedPort == nil { return "请填写有效端口号（1 – 65535）" }
        if remotePlaintextBlocked { return "远程明文连接需先勾选上方风险确认" }
        if draft.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "请填写连接名称" }
        if draft.host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "请填写主机地址" }
        if draft.username.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "请填写用户名" }
        return nil
    }

    var portInputBinding: Binding<String> {
        Binding(
            get: { portInput },
            set: { raw in
                let sanitized = ConnectionFormHelper.sanitizePortInput(raw)
                portInput = sanitized.text
                if let validPort = sanitized.port {
                    draft.port = validPort
                }
            }
        )
    }

    var envToneBinding: Binding<EnvironmentTone> {
        Binding(
            get: { draft.environmentTag.tone },
            set: { newTone in
                draft.environmentTag = ConnectionFormHelper.environmentTag(for: newTone)
                if draft.connectionId == nil {
                    draft.safetyProfile = (newTone == .staging || newTone == .prod) ? .protected : .standard
                }
            }
        )
    }

    func optionalBinding(_ source: Binding<String?>) -> Binding<String> {
        Binding(
            get: { source.wrappedValue ?? "" },
            set: { source.wrappedValue = $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : $0 }
        )
    }

    func syncLocalFormState() {
        portInput = String(draft.port)
        confirmedRemotePlaintext = false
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

    func applyTlsSelectionToDraft() {
        switch tlsMode {
        case .verifyFull: draft.tlsPolicy = .verifyFull(customCaPem: customCaPem)
        case .verifyCa: draft.tlsPolicy = .verifyCa(customCaPem: customCaPem)
        case .requiredNoVerify: draft.tlsPolicy = .requiredNoVerify
        case .disabled: draft.tlsPolicy = .disabled
        }
    }
}
