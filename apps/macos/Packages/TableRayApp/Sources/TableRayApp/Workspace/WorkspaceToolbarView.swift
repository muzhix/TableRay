import SwiftUI

/// Tri-modal centered workspace context capsule combining environment badge, safety guard,
/// TLS posture, dialect/version, connection, database/schema, and active object (`DESIGN.md §3.1, §4.1`).
public struct WorkspaceContextCapsule: View {
    public let profile: AppConnectionProfile
    public let capabilityMatrix: AppCapabilityMatrix?
    public let activeDatabase: String?
    public let activeTab: WorkspaceTabItem?
    public let isCompact: Bool
    public let onCloseWorkspaceWindow: (() -> Void)?

    @State private var isDetailsPopoverPresented = false

    public init(
        profile: AppConnectionProfile,
        capabilityMatrix: AppCapabilityMatrix?,
        activeDatabase: String?,
        activeTab: WorkspaceTabItem?,
        isCompact: Bool,
        onCloseWorkspaceWindow: (() -> Void)? = nil
    ) {
        self.profile = profile
        self.capabilityMatrix = capabilityMatrix
        self.activeDatabase = activeDatabase
        self.activeTab = activeTab
        self.isCompact = isCompact
        self.onCloseWorkspaceWindow = onCloseWorkspaceWindow
    }

    public var body: some View {
        Button {
            isDetailsPopoverPresented.toggle()
        } label: {
            HStack(spacing: 6) {
                envChip
                safetyChipIfNeeded
                tlsChip
                Divider()
                    .frame(height: 12)
                    .opacity(0.45)
                Text(verbatim: technicalPathText)
                    .font(SemanticTokens.contextCapsuleMonoFont)
                    .foregroundStyle(SemanticTokens.primaryText)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            .padding(.horizontal, 10)
            .frame(height: 26)
            .frame(maxWidth: isCompact ? 420 : 680)
            .background(
                SemanticTokens.environmentTintFill(for: profile.environmentTag.tone),
                in: RoundedRectangle(cornerRadius: 7)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 7)
                    .strokeBorder(
                        SemanticTokens.environmentTintBorder(for: profile.environmentTag.tone),
                        lineWidth: 0.75
                    )
            )
        }
        .buttonStyle(.plain)
        .popover(isPresented: $isDetailsPopoverPresented, arrowEdge: .bottom) {
            WorkspaceConnectionDetailsPopover(
                profile: profile,
                capabilityMatrix: capabilityMatrix,
                activeDatabase: activeDatabase,
                activeTab: activeTab,
                onCloseWorkspaceWindow: onCloseWorkspaceWindow.map { handler in
                    {
                        isDetailsPopoverPresented = false
                        handler()
                    }
                }
            )
        }
        .help("点击查看当前连接与目标身份详情")
        .accessibilityLabel("环境 \(profile.environmentTag.name)，\(technicalPathText)")
    }

    private var toneColor: Color {
        SemanticTokens.environmentColor(for: profile.environmentTag.tone)
    }

    private var envChip: some View {
        HStack(spacing: 4) {
            Image(systemName: profile.environmentTag.symbolName)
                .font(.system(size: 10, weight: .semibold))
            Text(profile.environmentTag.name)
                .font(.system(size: 11.5, weight: .semibold))
        }
        .foregroundStyle(toneColor)
    }

    @ViewBuilder
    private var safetyChipIfNeeded: some View {
        if profile.safetyProfile != .standard {
            HStack(spacing: 3) {
                Image(systemName: profile.safetyProfile == .readOnlyGuard ? "lock.fill" : "shield.fill")
                    .font(.system(size: 9.5, weight: .semibold))
                Text(profile.safetyProfile.rawValue)
                    .font(.system(size: 10.5, weight: .medium))
            }
            .foregroundStyle(
                profile.safetyProfile == .protected
                    ? SemanticTokens.warningAccent
                    : SemanticTokens.secondaryText
            )
            .padding(.horizontal, 5)
            .padding(.vertical, 1.5)
            .background(SemanticTokens.embeddedNeutralChipSurface, in: Capsule())
        }
    }

    private var tlsChip: some View {
        ConnectionChannelBadge(
            tlsPolicy: profile.tlsPolicy,
            sshPolicy: profile.sshPolicy,
            isLocalHost: profile.isLocalHost,
            compact: isCompact,
            pillStyle: false
        )
    }

    private var technicalPathText: String {
        var parts: [String] = []
        if !isCompact {
            if let caps = capabilityMatrix {
                let versionPart = caps.parsedVersion?.shortVersion ?? caps.serverVersion
                parts.append("\(caps.serverFlavorLabel) \(versionPart)")
            } else {
                parts.append(profile.engineKind.rawValue)
            }
        }
        parts.append(profile.name)
        if let dbName = resolvedDatabaseName, !dbName.isEmpty {
            parts.append(dbName)
        }
        if let schema = resolvedSchemaName, !schema.isEmpty {
            parts.append(schema)
        }
        if let activeTab {
            switch activeTab {
            case let .table(state):
                parts.append(state.target.objectName)
            case let .sql(state):
                parts.append(state.title)
            }
        }
        return parts.joined(separator: " : ")
    }

    private var resolvedDatabaseName: String? {
        switch activeTab {
        case let .table(state):
            state.target.database
        case let .sql(state):
            state.databaseName.isEmpty ? activeDatabase : state.databaseName
        case nil:
            activeDatabase ?? profile.defaultDatabase
        }
    }

    private var resolvedSchemaName: String? {
        switch activeTab {
        case let .table(state):
            state.target.schema
        case let .sql(state):
            state.searchPath
        case nil:
            nil
        }
    }
}

/// Read-only connection and target identity details popover triggered from `WorkspaceContextCapsule`.
struct WorkspaceConnectionDetailsPopover: View {
    let profile: AppConnectionProfile
    let capabilityMatrix: AppCapabilityMatrix?
    let activeDatabase: String?
    let activeTab: WorkspaceTabItem?
    let onCloseWorkspaceWindow: (() -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            HStack {
                EnvironmentBadge(
                    tag: profile.environmentTag,
                    safetyProfile: profile.safetyProfile,
                    isDemoData: false
                )
                Spacer()
                Text(verbatim: "r\(profile.configRevision)")
                    .font(.caption.monospaced())
                    .foregroundStyle(SemanticTokens.tertiaryText)
            }

            Divider()

            Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 6) {
                detailRow("连接配置", value: profile.name)
                detailRow(profile.endpoint.kind == .localFile ? "文件路径" : "端点地址", value: profile.endpointSummary)
                if profile.endpoint.kind != .localFile { detailRow("账号", value: profile.username) }
                detailRow("数据库引擎", value: versionSummary)
                if let caps = capabilityMatrix { detailRow("支持等级", value: caps.supportTier.badgeLabel) }
                if profile.endpoint.kind != .localFile { detailRow("TLS 策略", value: tlsSummary) }
                if case let .openSsh(bastionHost, bastionPort, bastionUser, _, _) = profile.sshPolicy {
                    detailRow("SSH 隧道", value: "\(bastionUser)@\(bastionHost):\(String(bastionPort))")
                }
                if let dbName = activeDatabase ?? profile.defaultDatabase, !dbName.isEmpty {
                    detailRow("当前库", value: dbName)
                }
                if case let .table(state) = activeTab {
                    let targetPath = state.target.schema.map { "\($0).\(state.target.objectName)" }
                        ?? state.target.objectName
                    detailRow("目标对象", value: targetPath)
                }
            }

            if let onCloseWorkspaceWindow {
                Divider()
                HStack {
                    Button(role: .destructive, action: onCloseWorkspaceWindow) {
                        Label("断开并关闭窗口", systemImage: "xmark.circle")
                    }
                    .controlSize(.small)
                    Spacer()
                    Text("⌘⇧W")
                        .font(.caption.monospaced())
                        .foregroundStyle(SemanticTokens.tertiaryText)
                }
            }
        }
        .padding(SemanticTokens.spacingMD)
        .frame(width: 320)
    }

    private func detailRow(_ label: String, value: String) -> some View {
        GridRow {
            Text(label)
                .font(.caption)
                .foregroundStyle(SemanticTokens.secondaryText)
            Text(verbatim: value)
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
                .textSelection(.enabled)
        }
    }

    private var versionSummary: String {
        guard let caps = capabilityMatrix else { return profile.engineKind.rawValue }
        let versionText = caps.parsedVersion?.shortVersion ?? caps.serverVersion
        return "\(caps.serverFlavorLabel) · \(versionText)"
    }

    private var tlsSummary: String {
        switch profile.tlsPolicy {
        case .verifyFull: "VerifyFull（完整校验证书与主机名）"
        case .verifyCa: "VerifyCa（校验 CA 证书链）"
        case .requiredNoVerify: "RequiredNoVerify（加密但不校验证书）"
        case .disabled:
            if profile.sshPolicy.isEnabled {
                "Disabled（SSH 隧道加密，隧道内明文）"
            } else if profile.isLocalHost {
                "Disabled（本机明文）"
            } else {
                "Disabled（明文传输 · 高风险）"
            }
        }
    }
}

/// Quick database switcher menu placed in the unified toolbar left cluster.
public struct WorkspaceDatabasePickerMenu: View {
    public let databases: [AppDatabaseEntry]
    public let activeDatabase: String?
    public let onSelectDatabase: (String) -> Void
    public let onExportDatabaseMultiTable: (() -> Void)?
    public let onQuickDumpDatabaseSql: ((AppSqlDumpContent) -> Void)?

    public init(
        databases: [AppDatabaseEntry],
        activeDatabase: String?,
        onSelectDatabase: @escaping (String) -> Void,
        onExportDatabaseMultiTable: (() -> Void)? = nil,
        onQuickDumpDatabaseSql: ((AppSqlDumpContent) -> Void)? = nil
    ) {
        self.databases = databases
        self.activeDatabase = activeDatabase
        self.onSelectDatabase = onSelectDatabase
        self.onExportDatabaseMultiTable = onExportDatabaseMultiTable
        self.onQuickDumpDatabaseSql = onQuickDumpDatabaseSql
    }

    public var body: some View {
        Menu {
            let userDbs = databases.filter { !$0.isSystem }
            let sysDbs = databases.filter(\.isSystem)

            if userDbs.isEmpty, sysDbs.isEmpty {
                Text("暂无可选数据库")
            } else {
                ForEach(userDbs) { dbEntry in
                    dbMenuButton(dbEntry)
                }
                if !sysDbs.isEmpty {
                    Divider()
                    Menu("系统库") {
                        ForEach(sysDbs) { dbEntry in
                            dbMenuButton(dbEntry)
                        }
                    }
                }
            }

            if let activeDatabase, !activeDatabase.isEmpty, hasExportActions {
                Divider()
                if let onExportDatabaseMultiTable {
                    Button("批量导出「\(activeDatabase)」多表 SQL…", action: onExportDatabaseMultiTable)
                }
                if let onQuickDumpDatabaseSql {
                    Menu("转储「\(activeDatabase)」SQL 文件") {
                        Button("结构与数据 (.sql)…") {
                            onQuickDumpDatabaseSql(.structureAndData)
                        }
                        Button("仅结构 (.sql)…") {
                            onQuickDumpDatabaseSql(.structureOnly)
                        }
                    }
                }
            }
        } label: {
            HStack(spacing: 4) {
                Image(systemName: "cylinder.split.1x2")
                if let activeDatabase, !activeDatabase.isEmpty {
                    Text(verbatim: activeDatabase)
                        .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                        .lineLimit(1)
                        .frame(maxWidth: 110)
                }
            }
        }
        .help("切换当前焦点数据库或导出当前库 SQL")
    }

    private var hasExportActions: Bool {
        onExportDatabaseMultiTable != nil || onQuickDumpDatabaseSql != nil
    }

    private func dbMenuButton(_ dbEntry: AppDatabaseEntry) -> some View {
        Button {
            onSelectDatabase(dbEntry.name)
        } label: {
            HStack {
                Text(verbatim: dbEntry.name)
                if dbEntry.name == activeDatabase {
                    Image(systemName: "checkmark")
                }
            }
        }
        .disabled(!dbEntry.accessible)
    }
}

/// Modal sheet for manual resolution of an open `VerificationItem` (`ADR-0002`).
struct WorkspaceVerificationClearSheet: View {
    let item: AppVerificationItem
    @Binding var reasonInput: String
    let onCancel: () -> Void
    let onConfirm: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            Text("待核实项人工消警")
                .font(.headline)
            Text("编号：\(item.verificationId) · 创建于 \(item.createdAt)")
                .font(.caption.monospaced())
            Text(item.expectedSummaryJson)
                .font(.caption.monospaced())
                .padding(8)
                .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 6))
            TextField("请输入核验结论原因（必填）", text: $reasonInput)
                .textFieldStyle(.roundedBorder)
            HStack {
                Spacer()
                Button("取消", action: onCancel)
                Button("确认消警", action: onConfirm)
                    .buttonStyle(.borderedProminent)
                    .disabled(reasonInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(SemanticTokens.spacingMD)
        .frame(width: 480)
    }
}
