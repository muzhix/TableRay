import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Dynamic Step 2 endpoint configuration card supporting `Tcp`, `LocalFile`, and `CloudHttp` (`ADR-0015`).
struct ConnectionEndpointFormSection: View {
    @Binding var draft: AppProfileDraft
    @Binding var passwordInput: String
    @Binding var sshPasswordInput: String
    @Binding var portInput: String
    @Binding var tlsMode: ConnectionTlsModeSelection
    @Binding var customCaPem: String?
    @Binding var confirmedRemotePlaintext: Bool
    let formResetToken: UUID
    let onApplyTlsPolicy: () -> Void

    var body: some View {
        let entry = draft.engineKind.catalogEntry
        return ConnectionFormGroup {
            if entry.supportedEndpoints.count > 1 {
                endpointModeSwitcher(supported: entry.supportedEndpoints)
                Divider()
                    .opacity(0.55)
                    .padding(.vertical, 2)
            }

            switch draft.endpoint.kind {
            case .tcp:
                tcpEndpointFields(supportsTimezone: entry.supportsTimezonePolicy)
            case .localFile:
                localFileEndpointFields
            case .cloudHttp:
                cloudHttpEndpointFields
            }
        }
    }
}

private extension ConnectionEndpointFormSection {
    func endpointModeSwitcher(supported: [AppEndpointKind]) -> some View {
        ConnectionFormRow("连接方式") {
            Picker("连接方式", selection: endpointKindBinding) {
                ForEach(supported, id: \.self) { kind in
                    Text(kind.rawValue).tag(kind)
                }
            }
            .labelsHidden()
            .pickerStyle(.segmented)
        }
    }

    var endpointKindBinding: Binding<AppEndpointKind> {
        Binding(
            get: { draft.endpoint.kind },
            set: { nextKind in
                guard nextKind != draft.endpoint.kind else { return }
                switch nextKind {
                case .tcp:
                    draft.endpoint = .tcp(
                        host: "127.0.0.1",
                        port: draft.engineKind.defaultPort,
                        username: "",
                        tlsPolicy: .disabled,
                        sshPolicy: .none,
                        credentialRef: nil
                    )
                case .localFile:
                    draft.endpoint = .localFile(
                        filePath: "",
                        openReadOnly: draft.safetyProfile == .readOnlyGuard,
                        createIfMissing: false,
                        enableForeignKeys: true,
                        busyTimeoutMs: 5000
                    )
                case .cloudHttp:
                    draft.endpoint = .cloudHttp(
                        endpointUrl: draft.engineKind == .libsql ? "libsql://" : "https://",
                        username: draft.engineKind == .clickhouse ? "default" : nil,
                        tlsPolicy: .verifyFull(customCaPem: nil),
                        credentialRef: nil,
                        extraParams: [:]
                    )
                }
            }
        )
    }

    @ViewBuilder
    func tcpEndpointFields(supportsTimezone: Bool) -> some View {
        let portInvalid = ConnectionFormHelper.sanitizePortInput(portInput).port == nil
        let hasStoredSecret = draft.credentialRef != nil && passwordInput.isEmpty

        tcpHostAndPortRow(portInvalid: portInvalid)
        tcpCredentialsRows(supportsTimezone: supportsTimezone, hasStoredSecret: hasStoredSecret)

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
            formResetToken: formResetToken,
            onApplyPolicy: onApplyTlsPolicy
        )
    }

    func tcpHostAndPortRow(portInvalid: Bool) -> some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingXS) {
            ConnectionFormRow("主机地址", isRequired: true) {
                TextField("127.0.0.1 或 db.example.internal", text: $draft.host)
                    .textFieldStyle(.roundedBorder)
                    .font(.body.monospacedDigit())

                ConnectionFormFieldLabel("端口", isRequired: true, isError: portInvalid)
                    .padding(.leading, 4)
                TextField(String(draft.engineKind.defaultPort), text: portInputBinding)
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
    }

    @ViewBuilder
    func tcpCredentialsRows(supportsTimezone: Bool, hasStoredSecret: Bool) -> some View {
        ConnectionFormRow("用户名", isRequired: true) {
            TextField("例如：tableray_ro", text: $draft.username)
                .textFieldStyle(.roundedBorder)

            if supportsTimezone {
                ConnectionFormFieldLabel("会话时区", width: ConnectionFormLayout.inlineLabelWidth)
                TextField("UTC / +08:00", text: optionalBinding($draft.timezonePolicy))
                    .textFieldStyle(.roundedBorder)
                    .frame(width: ConnectionFormLayout.secondaryFieldWidth)
            }
        }

        ConnectionFormRow("密码") {
            SecureField(
                hasStoredSecret ? "••••••••（留空保持不变）" : "输入密码（绝不落本地库）",
                text: $passwordInput
            )
            .textFieldStyle(.roundedBorder)

            ConnectionKeychainPill(hasStoredSecret: hasStoredSecret)
        }

        ConnectionFormRow("默认数据库") {
            TextField("可选，连接后优先定位的库名", text: optionalBinding($draft.defaultDatabase))
                .textFieldStyle(.roundedBorder)
        }
    }

    @ViewBuilder
    var localFileEndpointFields: some View {
        let isGuardReadOnly = draft.safetyProfile == .readOnlyGuard

        ConnectionFormRow("文件路径", isRequired: true) {
            TextField("通过右侧按钮选择本地数据库文件…", text: $draft.filePath)
                .textFieldStyle(.roundedBorder)
                .font(.system(size: 12, design: .monospaced))

            Button("选择文件…", action: browseLocalDatabaseFile)
                .controlSize(.small)

            Button("新建…", action: createLocalDatabaseFile)
                .controlSize(.small)
                .disabled(isGuardReadOnly)
        }

        VStack(alignment: .leading, spacing: 6) {
            Toggle("以只读模式打开（SQLITE_OPEN_READ_ONLY / AccessMode::ReadOnly）", isOn: readOnlyToggleBinding)
                .toggleStyle(.checkbox)
                .disabled(isGuardReadOnly)
                .font(.system(size: 12.5))

            if isGuardReadOnly {
                Text("当前连接启用了「只读护栏」，已自动锁定为只读打开。")
                    .font(.caption2)
                    .foregroundStyle(SemanticTokens.secondaryText)
            }

            if draft.engineKind == .sqlite || draft.engineKind == .libsql {
                Toggle("启用外键约束（PRAGMA foreign_keys = ON）", isOn: $draft.enableForeignKeys)
                    .toggleStyle(.checkbox)
                    .font(.system(size: 12.5))
            }
        }
        .padding(.leading, ConnectionFormLayout.controlLeadingInset)

        if draft.engineKind == .sqlite || draft.engineKind == .libsql {
            ConnectionFormRow("锁超时") {
                TextField("5000", text: busyTimeoutBinding)
                    .textFieldStyle(.roundedBorder)
                    .font(.body.monospacedDigit())
                    .frame(width: 96)
                Text("ms（并发访问忙等待上限）")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
                Spacer()
            }
        }
    }

    @ViewBuilder
    var cloudHttpEndpointFields: some View {
        let hasStoredSecret = draft.credentialRef != nil && passwordInput.isEmpty
        let isTokenOnly = draft.engineKind == .libsql

        ConnectionFormRow("端点 URL", isRequired: true) {
            TextField(
                isTokenOnly ? "libsql://my-db-org.turso.io" : "https://clickhouse.example.internal:8443",
                text: $draft.endpointUrl
            )
            .textFieldStyle(.roundedBorder)
            .font(.system(size: 12, design: .monospaced))
        }

        if !isTokenOnly {
            ConnectionFormRow("用户名") {
                TextField("default", text: $draft.username)
                    .textFieldStyle(.roundedBorder)
                ConnectionFormFieldLabel("默认库", width: ConnectionFormLayout.inlineLabelWidth)
                TextField("default", text: optionalBinding($draft.defaultDatabase))
                    .textFieldStyle(.roundedBorder)
                    .frame(width: ConnectionFormLayout.secondaryFieldWidth)
            }
        }

        ConnectionFormRow(isTokenOnly ? "Auth Token" : "密码 / 密钥") {
            SecureField(
                hasStoredSecret ? "••••••••（留空保持不变）" : (isTokenOnly ? "输入 Auth Token（独占存 Keychain）" : "输入密码（绝不落本地库）"),
                text: $passwordInput
            )
            .textFieldStyle(.roundedBorder)

            ConnectionKeychainPill(hasStoredSecret: hasStoredSecret)
        }

        Divider()
            .opacity(0.55)
            .padding(.vertical, 2)

        ConnectionTlsRows(
            tlsMode: $tlsMode,
            customCaPem: $customCaPem,
            confirmedRemotePlaintext: $confirmedRemotePlaintext,
            sshPolicy: .constant(.none),
            sshPasswordInput: .constant(""),
            host: draft.endpoint.isLocalHost ? "127.0.0.1" : draft.endpointUrl,
            formResetToken: formResetToken,
            onApplyPolicy: onApplyTlsPolicy
        )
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

    var readOnlyToggleBinding: Binding<Bool> {
        Binding(
            get: { draft.safetyProfile == .readOnlyGuard ? true : draft.openReadOnly },
            set: { draft.openReadOnly = $0 }
        )
    }

    var busyTimeoutBinding: Binding<String> {
        Binding(
            get: { String(draft.busyTimeoutMs) },
            set: { raw in
                let digits = raw.filter { $0.isASCII && $0.isNumber }
                if let val = UInt32(digits) {
                    draft.busyTimeoutMs = min(val, 600_000)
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

    func browseLocalDatabaseFile() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.prompt = "选择数据库文件"
        let extensions = draft.engineKind == .duckdb
            ? ["duckdb", "ddb", "db"]
            : ["sqlite", "sqlite3", "db", "db3"]
        panel.allowedContentTypes = extensions.compactMap { UTType(filenameExtension: $0) }
        if panel.runModal() == .OK, let url = panel.url {
            draft.filePath = url.path
            draft.createIfMissing = false
            if draft.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                draft.name = url.deletingPathExtension().lastPathComponent
            }
        }
    }

    func createLocalDatabaseFile() {
        let panel = NSSavePanel()
        panel.prompt = "创建数据库文件"
        let ext = draft.engineKind == .duckdb ? "duckdb" : "sqlite"
        panel.nameFieldStringValue = "local.\(ext)"
        if let type = UTType(filenameExtension: ext) {
            panel.allowedContentTypes = [type]
        }
        if panel.runModal() == .OK, let url = panel.url {
            draft.filePath = url.path
            draft.createIfMissing = true
            draft.openReadOnly = false
            if draft.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                draft.name = url.deletingPathExtension().lastPathComponent
            }
        }
    }
}
