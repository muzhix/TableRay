import AppKit
import SwiftUI

/// Modal editor sheet form for creating or modifying a single `ConnectionProfile`
/// with compact macOS horizontal-label layout, 4-tier TLS & orthogonal `SafetyProfile`.
public struct ConnectionFormView: View {
    @Binding public var draft: AppProfileDraft
    @Binding public var passwordInput: String
    @Binding public var sshPasswordInput: String
    public let isCreatingNew: Bool
    public let configRevision: UInt64?
    public let formResetToken: UUID
    public let testResult: AppConnectionTestResult?
    public let isTesting: Bool
    public let onCancel: () -> Void
    public let onRequestDelete: (() -> Void)?
    public let onTestConnection: () -> Void
    public let onSave: () -> Void
    public let onConnectNow: () -> Void

    @State private var tlsMode: ConnectionTlsModeSelection = .verifyFull
    @State private var customCaPem: String?
    @State private var confirmedRemotePlaintext = false
    @State private var portInput = ""
    @State private var initialDraftSnapshot: AppProfileDraft?
    @State private var isDiscardAlertPresented = false

    public init(
        draft: Binding<AppProfileDraft>,
        passwordInput: Binding<String>,
        sshPasswordInput: Binding<String> = .constant(""),
        isCreatingNew: Bool = true,
        configRevision: UInt64? = nil,
        formResetToken: UUID = UUID(),
        testResult: AppConnectionTestResult?,
        isTesting: Bool,
        onCancel: @escaping () -> Void = {},
        onRequestDelete: (() -> Void)? = nil,
        onTestConnection: @escaping () -> Void,
        onSave: @escaping () -> Void,
        onConnectNow: @escaping () -> Void
    ) {
        _draft = draft
        _passwordInput = passwordInput
        _sshPasswordInput = sshPasswordInput
        self.isCreatingNew = isCreatingNew
        self.configRevision = configRevision
        self.formResetToken = formResetToken
        self.testResult = testResult
        self.isTesting = isTesting
        self.onCancel = onCancel
        self.onRequestDelete = onRequestDelete
        self.onTestConnection = onTestConnection
        self.onSave = onSave
        self.onConnectNow = onConnectNow
    }

    public var body: some View {
        VStack(spacing: 0) {
            ConnectionFormHeader(
                isCreatingNew: isCreatingNew,
                configRevision: configRevision,
                draft: draft
            )
            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
                    identityGroup
                    endpointAndSecurityGroup
                    if let testResult {
                        ConnectionTestResultBanner(result: testResult)
                    }
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 14)
            }
            .background(SemanticTokens.windowBackground)

            Divider()
            actionBar
        }
        .onAppear {
            syncLocalFormState()
            initialDraftSnapshot = draft
        }
        .onChange(of: formResetToken) { _, _ in
            syncLocalFormState()
            initialDraftSnapshot = draft
        }
        .onChange(of: draft.port) { _, newPort in
            if ConnectionFormHelper.sanitizePortInput(portInput).port != newPort {
                portInput = String(newPort)
            }
        }
        .alert("放弃未保存的更改？", isPresented: $isDiscardAlertPresented) {
            Button("继续编辑", role: .cancel) {}
            Button("放弃更改", role: .destructive, action: onCancel)
        } message: {
            Text("当前连接配置表单中有尚未保存的修改，关闭后将不会保留。")
        }
    }
}

private extension ConnectionFormView {
    var hasUnsavedChanges: Bool {
        guard let initial = initialDraftSnapshot else { return false }
        return draft != initial || !passwordInput.isEmpty
    }

    func handleCancelTap() {
        if hasUnsavedChanges {
            isDiscardAlertPresented = true
        } else {
            onCancel()
        }
    }

    var identityGroup: some View {
        ConnectionFormGroup {
            ConnectionFormRow("连接名称", isRequired: true) {
                TextField("例如：本地开发 MySQL", text: $draft.name)
                    .textFieldStyle(.roundedBorder)

                ConnectionFormFieldLabel("所属分组", width: ConnectionFormLayout.inlineLabelWidth)
                TextField("默认分组", text: $draft.groupName)
                    .textFieldStyle(.roundedBorder)
                    .frame(width: ConnectionFormLayout.secondaryFieldWidth)
            }

            ConnectionFormRow("数据库方言") {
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

                ConnectionFormFieldLabel("环境标签", width: ConnectionFormLayout.inlineLabelWidth)
                Picker("环境标签", selection: envToneBinding) {
                    ForEach(EnvironmentTone.allCases, id: \.self) { tone in
                        let tag = ConnectionFormHelper.environmentTag(for: tone)
                        Label(tag.name, systemImage: tag.symbolName).tag(tone)
                    }
                }
                .labelsHidden()
                .pickerStyle(.menu)
                .frame(width: ConnectionFormLayout.secondaryFieldWidth, alignment: .leading)
            }

            VStack(alignment: .leading, spacing: SemanticTokens.spacingXS) {
                ConnectionFormRow("安全护栏") {
                    Picker("安全护栏", selection: $draft.safetyProfile) {
                        ForEach(AppSafetyProfile.allCases, id: \.self) { profile in
                            Text(profile.rawValue).tag(profile)
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.segmented)
                }
                Text("与环境标签正交：受保护环境提交前需输入库名二次确认；只读护栏阻断一切写入")
                    .font(.caption2)
                    .foregroundStyle(SemanticTokens.tertiaryText)
                    .padding(.leading, ConnectionFormLayout.controlLeadingInset)
            }
        }
    }

    var endpointAndSecurityGroup: some View {
        let portInvalid = parsedPort == nil
        let hasStoredSecret = draft.credentialRef != nil && passwordInput.isEmpty

        return ConnectionFormGroup {
            VStack(alignment: .leading, spacing: SemanticTokens.spacingXS) {
                ConnectionFormRow("主机地址", isRequired: true) {
                    TextField("127.0.0.1 或 db.example.internal", text: $draft.host)
                        .textFieldStyle(.roundedBorder)
                        .font(.body.monospacedDigit())

                    ConnectionFormFieldLabel("端口", isRequired: true, isError: portInvalid)
                        .padding(.leading, 4)
                    TextField(draft.dialect == .mysql84 ? "3306" : "5432", text: portInputBinding)
                        .textFieldStyle(.roundedBorder)
                        .font(.body.monospacedDigit())
                        .frame(width: ConnectionFormLayout.portFieldWidth)
                }

                if portInvalid {
                    HStack {
                        Spacer()
                        Text("端口需为 1 – 65535")
                            .font(.caption2)
                            .foregroundStyle(SemanticTokens.dangerAccent)
                    }
                }
            }

            ConnectionFormRow("用户名", isRequired: true) {
                TextField("例如：tableray_ro", text: $draft.username)
                    .textFieldStyle(.roundedBorder)

                ConnectionFormFieldLabel("会话时区", width: ConnectionFormLayout.inlineLabelWidth)
                TextField("UTC / +08:00", text: optionalBinding($draft.timezonePolicy))
                    .textFieldStyle(.roundedBorder)
                    .frame(width: ConnectionFormLayout.secondaryFieldWidth)
            }

            ConnectionFormRow("密码") {
                SecureField(
                    hasStoredSecret ? "••••••••（留空保持不变）" : "输入密码（绝不落本地库）",
                    text: $passwordInput
                )
                .textFieldStyle(.roundedBorder)

                keychainIndicatorPill(hasStoredSecret: hasStoredSecret)
            }

            ConnectionFormRow("默认数据库") {
                TextField("可选，连接后优先定位的库名", text: optionalBinding($draft.defaultDatabase))
                    .textFieldStyle(.roundedBorder)
            }

            Divider()
                .opacity(0.55)
                .padding(.vertical, 2)

            ConnectionTlsRows(
                tlsMode: $tlsMode,
                customCaPem: $customCaPem,
                confirmedRemotePlaintext: $confirmedRemotePlaintext,
                sshPolicy: $draft.sshPolicy,
                sshPasswordInput: $sshPasswordInput,
                host: draft.host,
                onApplyPolicy: applyTlsSelectionToDraft
            )
        }
    }

    func keychainIndicatorPill(hasStoredSecret: Bool) -> some View {
        HStack(spacing: 5) {
            Image(systemName: hasStoredSecret ? "key.fill" : "lock.shield")
                .font(.caption)
                .foregroundStyle(hasStoredSecret ? SemanticTokens.successAccent : SemanticTokens.secondaryText)
            Text(hasStoredSecret ? "已存于 Keychain" : "独占存 Keychain")
                .font(.caption)
                .foregroundStyle(hasStoredSecret ? SemanticTokens.primaryText : SemanticTokens.secondaryText)
                .lineLimit(1)
        }
        .padding(.horizontal, 10)
        .frame(width: ConnectionFormLayout.secondaryFieldWidth, height: 22)
        .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 5))
        .overlay(
            RoundedRectangle(cornerRadius: 5)
                .strokeBorder(SemanticTokens.separator.opacity(0.45), lineWidth: 0.75)
        )
        .help(
            hasStoredSecret
                ? "密码已独占保存于本机 Keychain（留空保持不变，输入新密码可覆盖）"
                : "密码独占存入本机 Keychain，绝不落本地库"
        )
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

            if !isCreatingNew, let onRequestDelete {
                Button("删除连接…", role: .destructive, action: onRequestDelete)
            }

            if let hint = validationHint {
                Text(hint)
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(1)
            }

            Spacer(minLength: SemanticTokens.spacingSM)

            Button("取消", action: handleCancelTap)
                .keyboardShortcut(.cancelAction)

            Button("保存", action: onSave)
                .disabled(!canSaveOrConnect)

            Button("保存并连接", action: onConnectNow)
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
        tlsMode == .disabled
            && !draft.sshPolicy.isEnabled
            && !ConnectionFormHelper.isLocalHost(draft.host)
            && !confirmedRemotePlaintext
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
