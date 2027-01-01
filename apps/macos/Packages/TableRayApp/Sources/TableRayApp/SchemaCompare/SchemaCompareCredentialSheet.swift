import SwiftUI

/// Lightweight in-window credential sheet used when capturing a snapshot for an unopened profile
/// whose Keychain secret is missing (never launches an extra workspace window).
public struct SchemaCompareCredentialSheet: View {
    public let prompt: SchemaCompareCredentialPrompt
    public let onCancel: () -> Void
    public let onSubmit: (String, String?) -> Void

    @State private var dbPassword = ""
    @State private var sshPassword = ""

    public init(
        prompt: SchemaCompareCredentialPrompt,
        onCancel: @escaping () -> Void,
        onSubmit: @escaping (String, String?) -> Void
    ) {
        self.prompt = prompt
        self.onCancel = onCancel
        self.onSubmit = onSubmit
    }

    public var body: some View {
        AppModalSheetScaffold(
            title: "输入临时连接凭据",
            subtitle: "\(prompt.sideLabel) · \(prompt.profile.name)",
            systemImage: "key.fill",
            headerTrailing: {
                EnvironmentBadge(
                    tag: prompt.profile.environmentTag,
                    safetyProfile: prompt.profile.safetyProfile,
                    isDemoData: false
                )
            },
            content: {
                AppInlineCallout(
                    prompt.reason,
                    systemImage: "lock.shield",
                    color: SemanticTokens.interactiveAccent
                )
                AppFormGroupCard(title: "短期只读采集凭据（握手后立即擦除）") {
                    AppFormRow("数据库密码", labelWidth: 84, isRequired: true) {
                        SecureField("密码或访问 Token", text: $dbPassword)
                            .textFieldStyle(.roundedBorder)
                    }
                    if prompt.requiresSshPassword {
                        AppFormRow("SSH 口令", labelWidth: 84, isRequired: true) {
                            SecureField("SSH 跳板机口令", text: $sshPassword)
                                .textFieldStyle(.roundedBorder)
                        }
                    }
                }
            },
            footerTrailing: {
                Button("取消", role: .cancel, action: onCancel)
                    .keyboardShortcut(.cancelAction)
                Button("继续采集快照") {
                    onSubmit(dbPassword, prompt.requiresSshPassword ? sshPassword : nil)
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
            }
        )
        .frame(width: 480, height: prompt.requiresSshPassword ? 330 : 290)
    }
}
