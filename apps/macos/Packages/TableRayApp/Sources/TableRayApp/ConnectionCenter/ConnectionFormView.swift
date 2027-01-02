import AppKit
import SwiftUI

/// Step 2 modal editor sheet form for configuring or modifying a single `ConnectionProfile`
/// with polymorphic `Tcp` / `LocalFile` / `CloudHttp` endpoint cards, 4-tier TLS & orthogonal `SafetyProfile`.
public struct ConnectionFormView: View {
    @Binding public var draft: AppProfileDraft
    @Binding public var passwordInput: String
    @Binding public var sshPasswordInput: String
    public let isCreatingNew: Bool
    public let configRevision: UInt64?
    public let formResetToken: UUID
    public let testResult: AppConnectionTestResult?
    public let isTesting: Bool
    public let onChangeEngine: (() -> Void)?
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
        onChangeEngine: (() -> Void)? = nil,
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
        self.onChangeEngine = onChangeEngine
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
                draft: draft,
                onChangeEngine: onChangeEngine
            )
            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
                    identityGroup
                    ConnectionEndpointFormSection(
                        draft: $draft,
                        passwordInput: $passwordInput,
                        sshPasswordInput: $sshPasswordInput,
                        portInput: $portInput,
                        tlsMode: $tlsMode,
                        customCaPem: $customCaPem,
                        confirmedRemotePlaintext: $confirmedRemotePlaintext,
                        formResetToken: formResetToken,
                        onApplyTlsPolicy: applyTlsSelectionToDraft
                    )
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
        .onChange(of: draft.endpoint.kind) { _, _ in
            syncLocalFormState()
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
        return draft != initial || !passwordInput.isEmpty || !sshPasswordInput.isEmpty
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
                TextField("例如：本地开发 \(draft.engineKind.rawValue)", text: $draft.name)
                    .textFieldStyle(.roundedBorder)

                ConnectionFormFieldLabel("所属分组", width: ConnectionFormLayout.inlineLabelWidth)
                TextField("默认分组", text: $draft.groupName)
                    .textFieldStyle(.roundedBorder)
                    .frame(width: ConnectionFormLayout.secondaryFieldWidth)
            }

            ConnectionFormRow("环境标签") {
                Picker("环境标签", selection: envToneBinding) {
                    ForEach(EnvironmentTone.allCases, id: \.self) { tone in
                        let tag = ConnectionFormHelper.environmentTag(for: tone)
                        Label(tag.name, systemImage: tag.symbolName).tag(tone)
                    }
                }
                .labelsHidden()
                .pickerStyle(.menu)
                .frame(width: ConnectionFormLayout.secondaryFieldWidth, alignment: .leading)

                Spacer(minLength: 4)

                if !isCreatingNew {
                    Text("编辑已有连接时引擎类型已锁定（如需更换请新建连接）")
                        .font(.caption2)
                        .foregroundStyle(SemanticTokens.tertiaryText)
                        .lineLimit(1)
                }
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
        guard draft.endpoint.kind != .localFile else { return false }
        return tlsMode == .disabled && !draft.sshPolicy.isEnabled
            && !draft.endpoint.isLocalHost && !confirmedRemotePlaintext
    }

    var sshFieldsValid: Bool {
        switch draft.sshPolicy {
        case .none:
            true
        case let .openSsh(host, port, user, _, _):
            !host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && !user.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && port > 0
        }
    }

    var canProbeConnection: Bool {
        switch draft.endpoint.kind {
        case .tcp:
            !draft.host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && parsedPort != nil
                && !draft.username.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                && sshFieldsValid
                && !remotePlaintextBlocked
        case .localFile:
            !draft.filePath.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        case .cloudHttp:
            isValidCloudHttpUrl(draft.endpointUrl) && !remotePlaintextBlocked
        }
    }

    var canSaveOrConnect: Bool {
        !draft.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && canProbeConnection
    }

    var validationHint: String? {
        if draft.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "请填写连接名称" }
        switch draft.endpoint.kind {
        case .tcp:
            if parsedPort == nil { return "请填写有效端口号（1 – 65535）" }
            if !sshFieldsValid { return "请填写 SSH 跳板机地址、端口与用户名" }
            if remotePlaintextBlocked { return "远程明文连接需先勾选上方风险确认" }
            if draft.host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "请填写主机地址" }
            if draft.username.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "请填写用户名" }
        case .localFile:
            if draft.filePath.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                return "请选择本地数据库文件路径"
            }
        case .cloudHttp:
            if !isValidCloudHttpUrl(draft.endpointUrl) {
                return "请填写以 http://、https:// 或 libsql:// 开头的有效端点 URL"
            }
            if remotePlaintextBlocked { return "远程明文连接需先勾选上方风险确认" }
        }
        return nil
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

    func isValidCloudHttpUrl(_ raw: String) -> Bool {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.hasPrefix("http://") || trimmed.hasPrefix("https://") || trimmed.hasPrefix("libsql://") else {
            return false
        }
        let afterScheme = trimmed.components(separatedBy: "://").dropFirst().joined(separator: "://")
        return !afterScheme.trimmingCharacters(in: CharacterSet(charactersIn: "/")).isEmpty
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
