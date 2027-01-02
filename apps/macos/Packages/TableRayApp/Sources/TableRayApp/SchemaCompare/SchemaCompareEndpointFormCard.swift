import SwiftUI

/// Single endpoint card (Desired or Target) inside `SchemaCompareEndpointSheet`,
/// featuring full-width aligned dropdown selectors for Connection, Database, and PostgreSQL Schema
/// with 3-tier metadata discovery, inline password unlock, and manual input fallback.
struct SchemaCompareEndpointFormCard: View {
    let title: String
    let roleSubtitle: String
    let isTarget: Bool
    let peerDialect: AppEngineKind?
    @Bindable var viewModel: SchemaCompareViewModel

    @State private var showInlinePassword = false
    @State private var inlineDbPassword = ""
    @State private var inlineSshPassword = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            cardHeader
            connectionSelectorField
            databaseSelectorField
            if selectedProfile?.engineKind.usesSchemaNamespace == true {
                schemaSelectorField
            }
            discoveryFooterRow
            if showInlinePassword {
                inlinePasswordPromptBox
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 10))
        .overlay(
            RoundedRectangle(cornerRadius: 10)
                .strokeBorder(cardBorderColor, lineWidth: isTarget && selectedProfile != nil ? 1 : 0.75)
        )
    }
}

private extension SchemaCompareEndpointFormCard {
    var selectedId: String? {
        isTarget ? viewModel.targetConnectionId : viewModel.desiredConnectionId
    }

    var selectedProfile: AppConnectionProfile? {
        isTarget ? viewModel.targetProfile : viewModel.desiredProfile
    }

    var databaseBinding: Binding<String> {
        isTarget ? $viewModel.targetDatabase : $viewModel.desiredDatabase
    }

    var schemaBinding: Binding<String> {
        isTarget ? $viewModel.targetSchema : $viewModel.desiredSchema
    }

    var discovery: SchemaCompareEndpointDiscoveryState {
        isTarget ? viewModel.targetDiscovery : viewModel.desiredDiscovery
    }

    var useManualDbBinding: Binding<Bool> {
        isTarget
            ? $viewModel.targetDiscovery.useManualDatabaseInput
            : $viewModel.desiredDiscovery.useManualDatabaseInput
    }

    var useManualSchemaBinding: Binding<Bool> {
        isTarget
            ? $viewModel.targetDiscovery.useManualSchemaInput
            : $viewModel.desiredDiscovery.useManualSchemaInput
    }

    var cardBorderColor: Color {
        guard isTarget, let profile = selectedProfile else {
            return SemanticTokens.borderSubtle
        }
        if profile.safetyProfile == .protected {
            return SemanticTokens.bannerWarningBorder
        }
        return SemanticTokens.environmentTintBorder(for: profile.environmentTag.tone)
    }

    var cardHeader: some View {
        HStack(alignment: .center, spacing: 6) {
            VStack(alignment: .leading, spacing: 1) {
                Text(title)
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(SemanticTokens.primaryText)
                Text(roleSubtitle)
                    .font(.system(size: 10.5))
                    .foregroundStyle(SemanticTokens.tertiaryText)
            }
            Spacer(minLength: 4)
            if let profile = selectedProfile {
                EnvironmentBadge(
                    tag: profile.environmentTag,
                    safetyProfile: profile.safetyProfile,
                    isDemoData: false
                )
            }
        }
    }

    var connectionSelectorField: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("连接配置")
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(SemanticTokens.secondaryText)

            let compatible = viewModel.profiles.filter { peerDialect == nil || $0.engineKind == peerDialect }
            let incompatible = viewModel.profiles.filter { peerDialect != nil && $0.engineKind != peerDialect }

            SchemaCompareFullWidthMenuPicker(
                title: selectedProfile.map { "\($0.name)（\($0.engineKind.rawValue)）" } ?? "请选择连接…",
                isPlaceholder: selectedProfile == nil,
                isMonospaced: false
            ) {
                if !compatible.isEmpty {
                    ForEach(compatible, id: \.connectionId) { profile in
                        Button {
                            showInlinePassword = false
                            viewModel.selectEndpointConnection(isTarget: isTarget, connectionId: profile.connectionId)
                        } label: {
                            HStack {
                                Text("\(profile.name)（\(profile.engineKind.rawValue) · \(profile.environmentTag.name)）")
                                if profile.connectionId == selectedId {
                                    Image(systemName: "checkmark")
                                }
                            }
                        }
                    }
                }
                if !incompatible.isEmpty {
                    Divider()
                    Section("其他方言（1.0 不支持跨方言比较）") {
                        ForEach(incompatible, id: \.connectionId) { profile in
                            Button {
                                showInlinePassword = false
                                viewModel.selectEndpointConnection(
                                    isTarget: isTarget,
                                    connectionId: profile.connectionId
                                )
                            } label: {
                                Text("\(profile.name)（\(profile.engineKind.rawValue) · 不兼容）")
                            }
                        }
                    }
                }
            }
            .accessibilityLabel("\(title)连接配置")
        }
    }

    var databaseSelectorField: some View {
        let dbs = discovery.selectableDatabases
        let hasChoices = !dbs.isEmpty && !useManualDbBinding.wrappedValue
        let currentDb = databaseBinding.wrappedValue.trimmingCharacters(in: .whitespacesAndNewlines)

        return VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 4) {
                Text("数据库")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(SemanticTokens.secondaryText)
                if discovery.isLoadingDatabases {
                    ProgressView().controlSize(.mini)
                }
                Spacer(minLength: 4)
                if !dbs.isEmpty {
                    Button(useManualDbBinding.wrappedValue ? "切换下拉" : "手动输入") {
                        useManualDbBinding.wrappedValue.toggle()
                    }
                    .buttonStyle(.plain)
                    .font(.system(size: 10.5))
                    .foregroundStyle(SemanticTokens.interactiveAccent)
                }
            }

            if hasChoices {
                SchemaCompareFullWidthMenuPicker(
                    title: currentDb.isEmpty ? "请选择数据库…" : currentDb,
                    isPlaceholder: currentDb.isEmpty,
                    isMonospaced: true
                ) {
                    ForEach(dbs) { dbEntry in
                        Button {
                            databaseBinding.wrappedValue = dbEntry.name
                            Task { await viewModel.handleEndpointDatabaseChanged(isTarget: isTarget) }
                        } label: {
                            HStack {
                                Text(dbEntry.name)
                                if dbEntry.name == currentDb {
                                    Image(systemName: "checkmark")
                                }
                            }
                        }
                    }
                }
                .accessibilityLabel("\(title)数据库选择")
            } else {
                TextField("输入或等待加载数据库名", text: databaseBinding)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12, design: .monospaced))
                    .onSubmit {
                        Task { await viewModel.handleEndpointDatabaseChanged(isTarget: isTarget) }
                    }
            }
        }
    }

    var schemaSelectorField: some View {
        let schemas = discovery.selectableSchemas
        let hasChoices = !schemas.isEmpty && !useManualSchemaBinding.wrappedValue
        let currentSchema = schemaBinding.wrappedValue.trimmingCharacters(in: .whitespacesAndNewlines)

        return VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 4) {
                Text("PostgreSQL Schema")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(SemanticTokens.secondaryText)
                if discovery.isLoadingSchemas {
                    ProgressView().controlSize(.mini)
                }
                Spacer(minLength: 4)
                if !schemas.isEmpty {
                    Button(useManualSchemaBinding.wrappedValue ? "切换下拉" : "手动输入") {
                        useManualSchemaBinding.wrappedValue.toggle()
                    }
                    .buttonStyle(.plain)
                    .font(.system(size: 10.5))
                    .foregroundStyle(SemanticTokens.interactiveAccent)
                }
            }

            if hasChoices {
                SchemaCompareFullWidthMenuPicker(
                    title: currentSchema.isEmpty ? "全部用户 Schema（整库）" : currentSchema,
                    isPlaceholder: false,
                    isMonospaced: !currentSchema.isEmpty
                ) {
                    Button {
                        schemaBinding.wrappedValue = ""
                        Task { await viewModel.handleEndpointSchemaChanged(isTarget: isTarget) }
                    } label: {
                        HStack {
                            Text("全部用户 Schema（整库）")
                            if currentSchema.isEmpty {
                                Image(systemName: "checkmark")
                            }
                        }
                    }
                    Divider()
                    ForEach(schemas) { entry in
                        Button {
                            schemaBinding.wrappedValue = entry.name
                            Task { await viewModel.handleEndpointSchemaChanged(isTarget: isTarget) }
                        } label: {
                            HStack {
                                Text(entry.isDefault ? "\(entry.name)（默认）" : entry.name)
                                if entry.name == currentSchema {
                                    Image(systemName: "checkmark")
                                }
                            }
                        }
                    }
                }
                .accessibilityLabel("\(title) Schema 选择")
            } else {
                TextField("留空比较全部用户 Schema（如 public）", text: schemaBinding)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12, design: .monospaced))
                    .onSubmit {
                        Task { await viewModel.handleEndpointSchemaChanged(isTarget: isTarget) }
                    }
            }
        }
    }

    @ViewBuilder
    var discoveryFooterRow: some View {
        if let profile = selectedProfile {
            HStack(spacing: 6) {
                if discovery.needsPassword {
                    Image(systemName: "key.fill")
                        .font(.system(size: 10))
                        .foregroundStyle(SemanticTokens.warningAccent)
                    Button("输入临时密码加载库/表列表") {
                        showInlinePassword.toggle()
                    }
                    .buttonStyle(.plain)
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(SemanticTokens.interactiveAccent)
                } else if let err = discovery.errorMessage {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 10))
                        .foregroundStyle(SemanticTokens.warningAccent)
                    Text(err)
                        .font(.system(size: 10.5))
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .lineLimit(1)
                        .help(err)
                } else if !discovery.databases.isEmpty {
                    Text("已加载 \(discovery.selectableDatabases.count) 库 · \(discovery.tables.count) 表")
                        .font(.system(size: 10.5).monospacedDigit())
                        .foregroundStyle(SemanticTokens.tertiaryText)
                } else {
                    Text("\(profile.host):\(profile.port)")
                        .font(.system(size: 10.5, design: .monospaced))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                        .lineLimit(1)
                }
                Spacer(minLength: 4)
                Button {
                    Task { await viewModel.refreshEndpointDiscovery(isTarget: isTarget, forceNetwork: true) }
                } label: {
                    Image(systemName: "arrow.clockwise")
                        .font(.system(size: 10.5))
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
                .buttonStyle(.plain)
                .disabled(discovery.isLoadingDatabases || discovery.isLoadingSchemas || discovery.isLoadingTables)
                .help("重新拉取该连接的库、Schema 与表清单")
            }
        }
    }

    @ViewBuilder
    var inlinePasswordPromptBox: some View {
        if let profile = selectedProfile {
            let needsSsh = profile.sshPolicy.credentialRef != nil
            VStack(alignment: .leading, spacing: 6) {
                SecureField("数据库密码 / Token（仅驻留内存）", text: $inlineDbPassword)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 11.5))
                if needsSsh {
                    SecureField("SSH 跳板机口令", text: $inlineSshPassword)
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 11.5))
                }
                HStack {
                    Spacer()
                    Button("取消") {
                        showInlinePassword = false
                        inlineDbPassword = ""
                        inlineSshPassword = ""
                    }
                    .controlSize(.mini)
                    Button("加载列表") {
                        viewModel.transientDbPasswords[profile.connectionId] = inlineDbPassword
                        if !inlineSshPassword.isEmpty {
                            viewModel.transientSshPasswords[profile.connectionId] = inlineSshPassword
                        }
                        showInlinePassword = false
                        inlineDbPassword = ""
                        inlineSshPassword = ""
                        Task { await viewModel.refreshEndpointDiscovery(isTarget: isTarget, forceNetwork: true) }
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.mini)
                }
            }
            .padding(8)
            .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 7))
        }
    }
}
