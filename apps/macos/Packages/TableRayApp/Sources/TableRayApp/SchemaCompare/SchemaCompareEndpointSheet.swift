import SwiftUI

/// Modal sheet to pick desired (source) & target endpoints, database/schema, and optional single-table focus.
public struct SchemaCompareEndpointSheet: View {
    @Bindable public var viewModel: SchemaCompareViewModel
    @Environment(\.dismiss) private var dismiss

    @State private var localTableFilter = ""

    public init(viewModel: SchemaCompareViewModel) {
        self.viewModel = viewModel
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            VStack(alignment: .leading, spacing: 2) {
                Text("配置跨环境结构比较双端")
                    .font(.headline)
                Text("左侧为期望结构（源端），右侧为准备修改（目标端）。1.0 仅生成并导出迁移 SQL，绝不跨环境直写。")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
            }

            Divider()

            HStack(alignment: .top, spacing: SemanticTokens.spacingMD) {
                SchemaCompareEndpointFormCard(
                    title: "期望结构（源端）",
                    profiles: viewModel.profiles,
                    selectedId: $viewModel.desiredConnectionId,
                    database: $viewModel.desiredDatabase,
                    schema: $viewModel.desiredSchema,
                    isTarget: false
                )

                VStack {
                    Spacer()
                    Image(systemName: "arrow.right.circle.fill")
                        .font(.title2)
                        .foregroundStyle(SemanticTokens.interactiveAccent)
                    Spacer()
                }

                SchemaCompareEndpointFormCard(
                    title: "准备修改（目标端）",
                    profiles: viewModel.profiles,
                    selectedId: $viewModel.targetConnectionId,
                    database: $viewModel.targetDatabase,
                    schema: $viewModel.targetSchema,
                    isTarget: true
                )
            }

            singleTableScopeCard
            dialectMismatchWarning

            Divider()

            HStack {
                Button("取消") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Spacer()
                Button("采集快照并开始比较") {
                    let trimmed = localTableFilter.trimmingCharacters(in: .whitespacesAndNewlines)
                    viewModel.focusedTableName = trimmed.isEmpty ? nil : trimmed
                    dismiss()
                    Task { await viewModel.captureAndCompare() }
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
                .disabled(!canStartCompare)
            }
        }
        .padding(SemanticTokens.spacingLG)
        .frame(width: 680)
        .onAppear {
            localTableFilter = viewModel.focusedTableName ?? ""
        }
    }

    private var singleTableScopeCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("比较范围（可选单表快速比较）")
                .font(.system(size: 12, weight: .semibold))
            HStack(spacing: SemanticTokens.spacingSM) {
                TextField("留空比较整库 / Schema；或输入单表名（如 orders）", text: $localTableFilter)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12, design: .monospaced))
                if !localTableFilter.isEmpty {
                    Button("恢复整库") { localTableFilter = "" }
                        .controlSize(.small)
                }
            }
        }
        .padding(10)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .stroke(SemanticTokens.borderSubtle, lineWidth: 1)
        )
    }

    @ViewBuilder
    private var dialectMismatchWarning: some View {
        if let pair = mismatchedDialectProfiles {
            HStack(spacing: 6) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(SemanticTokens.dangerAccent)
                Text("所选两端方言不同（\(pair.0.dialect.rawValue) vs \(pair.1.dialect.rawValue)），不支持跨异构方言比较。")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.dangerAccent)
            }
        }
    }

    private var mismatchedDialectProfiles: (AppConnectionProfile, AppConnectionProfile)? {
        guard let desired = viewModel.desiredProfile,
              let target = viewModel.targetProfile,
              desired.dialect != target.dialect
        else { return nil }
        return (desired, target)
    }

    private var canStartCompare: Bool {
        guard let desired = viewModel.desiredProfile,
              let target = viewModel.targetProfile,
              desired.dialect == target.dialect
        else { return false }
        return !viewModel.desiredDatabase.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && !viewModel.targetDatabase.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }
}

private struct SchemaCompareEndpointFormCard: View {
    let title: String
    let profiles: [AppConnectionProfile]
    @Binding var selectedId: String?
    @Binding var database: String
    @Binding var schema: String
    let isTarget: Bool

    var body: some View {
        let selectedProfile = profiles.first { $0.connectionId == selectedId }
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(title)
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(isTarget ? SemanticTokens.warningAccent : SemanticTokens.primaryText)
                Spacer()
                if let profile = selectedProfile {
                    EnvironmentBadge(
                        tag: profile.environmentTag,
                        safetyProfile: profile.safetyProfile,
                        isDemoData: false
                    )
                }
            }

            Picker("连接", selection: $selectedId) {
                Text("请选择连接…").tag(String?.none)
                ForEach(profiles, id: \.connectionId) { profile in
                    Text("\(profile.name)（\(profile.dialect.rawValue)）")
                        .tag(Optional(profile.connectionId))
                }
            }
            .labelsHidden()
            .onChange(of: selectedId) { _, newId in
                if let profile = profiles.first(where: { $0.connectionId == newId }) {
                    if let defDb = profile.defaultDatabase, !defDb.isEmpty {
                        database = defDb
                    }
                    schema = profile.dialect == .postgres17 ? "public" : ""
                }
            }

            VStack(alignment: .leading, spacing: 4) {
                Text("数据库名称")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
                TextField("database", text: $database)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12, design: .monospaced))
            }

            if selectedProfile?.dialect == .postgres17 {
                VStack(alignment: .leading, spacing: 4) {
                    Text("PostgreSQL Schema（留空比较全部用户 Schema）")
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.secondaryText)
                    TextField("public", text: $schema)
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 12, design: .monospaced))
                }
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .stroke(isTarget ? SemanticTokens.bannerWarningBorder : SemanticTokens.borderSubtle, lineWidth: 1)
        )
    }
}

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
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "key.fill")
                    .foregroundStyle(SemanticTokens.interactiveAccent)
                Text("输入临时连接凭据 · \(prompt.sideLabel)")
                    .font(.headline)
            }

            HStack(spacing: 8) {
                EnvironmentBadge(
                    tag: prompt.profile.environmentTag,
                    safetyProfile: prompt.profile.safetyProfile,
                    isDemoData: false
                )
                Text(prompt.profile.name)
                    .font(.subheadline.weight(.semibold))
            }

            Text(prompt.reason)
                .font(.caption)
                .foregroundStyle(SemanticTokens.secondaryText)

            VStack(alignment: .leading, spacing: 6) {
                Text("数据库密码 / Token")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
                SecureField("仅用于本次短期 Metadata 采集，采集后立即擦除", text: $dbPassword)
                    .textFieldStyle(.roundedBorder)
            }

            if prompt.requiresSshPassword {
                VStack(alignment: .leading, spacing: 6) {
                    Text("SSH 跳板机口令")
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.secondaryText)
                    SecureField("SSH 口令", text: $sshPassword)
                        .textFieldStyle(.roundedBorder)
                }
            }

            HStack {
                Button("取消", action: onCancel)
                    .keyboardShortcut(.cancelAction)
                Spacer()
                Button("继续采集快照") {
                    onSubmit(dbPassword, prompt.requiresSshPassword ? sshPassword : nil)
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(SemanticTokens.spacingLG)
        .frame(width: 440)
    }
}
