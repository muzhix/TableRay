import AppKit
import SwiftUI

/// Modal sheet for creating a new simple table (`blueprint.md §7.2`, `M4-03`/`M4-08`).
public struct CreateTableSheet: View {
    public let connectionId: String
    public let configRevision: UInt64
    public let accountContext: String
    public let environmentTag: EnvironmentTag
    public let safetyProfile: AppSafetyProfile
    public let dialect: AppDialect
    public let database: String
    public let schema: String?
    public let onPreviewPlan: (AppCreateTableDraft) -> Result<AppSingleTableDdlPlan, Error>
    public let onCreateTable: (AppCreateTableDraft, String?) async -> Result<Void, Error>
    public let onDismiss: () -> Void

    @State private var tableName = ""
    @State private var tableComment = ""
    @State private var engine = "InnoDB"
    @State private var charset = "utf8mb4"
    @State private var columns: [AppDraftCreateColumn] = [
        AppDraftCreateColumn(
            name: "id",
            dataType: "bigint",
            nullable: false,
            isPrimaryKey: true,
            autoIncrementOrIdentity: true
        ),
        AppDraftCreateColumn(
            name: "name",
            dataType: "varchar(64)",
            nullable: false,
            isPrimaryKey: false,
            autoIncrementOrIdentity: false
        ),
    ]
    @State private var protectedConfirmText = ""
    @State private var isSubmitting = false
    @State private var errorMessage: String?

    public init(
        connectionId: String,
        configRevision: UInt64,
        accountContext: String,
        environmentTag: EnvironmentTag,
        safetyProfile: AppSafetyProfile,
        dialect: AppDialect,
        database: String,
        schema: String?,
        onPreviewPlan: @escaping (AppCreateTableDraft) -> Result<AppSingleTableDdlPlan, Error>,
        onCreateTable: @escaping (AppCreateTableDraft, String?) async -> Result<Void, Error>,
        onDismiss: @escaping () -> Void
    ) {
        self.connectionId = connectionId
        self.configRevision = configRevision
        self.accountContext = accountContext
        self.environmentTag = environmentTag
        self.safetyProfile = safetyProfile
        self.dialect = dialect
        self.database = database
        self.schema = schema
        self.onPreviewPlan = onPreviewPlan
        self.onCreateTable = onCreateTable
        self.onDismiss = onDismiss
    }

    private var currentDraft: AppCreateTableDraft {
        let target = AppObjectIdentity(
            connectionId: connectionId,
            configRevision: configRevision,
            accountContext: accountContext,
            database: database,
            schema: schema,
            objectType: .table,
            objectName: tableName.trimmingCharacters(in: .whitespacesAndNewlines)
        )
        let trimmedComment = tableComment.trimmingCharacters(in: .whitespacesAndNewlines)
        return AppCreateTableDraft(
            target: target,
            dialect: dialect,
            comment: trimmedComment.isEmpty ? nil : trimmedComment,
            engine: dialect == .mysql84 ? engine : nil,
            charset: dialect == .mysql84 ? charset : nil,
            collation: nil,
            columns: columns
        )
    }

    private var previewResult: Result<AppSingleTableDdlPlan, Error> {
        onPreviewPlan(currentDraft)
    }

    private var requiresProtectedConfirm: Bool {
        safetyProfile == .protected
    }

    private var canSubmit: Bool {
        guard !isSubmitting, safetyProfile != .readOnlyGuard else { return false }
        guard case .success = previewResult else { return false }
        if requiresProtectedConfirm {
            return protectedConfirmText.trimmingCharacters(in: .whitespacesAndNewlines) == database
        }
        return true
    }

    public var body: some View {
        VStack(spacing: 0) {
            headerBar
            Divider()
            ScrollView {
                VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
                    tableMetaSection
                    columnsSection
                    ddlPreviewSection
                    if requiresProtectedConfirm {
                        protectedConfirmSection
                    }
                    if let errorMessage {
                        Text(errorMessage)
                            .font(.caption)
                            .foregroundStyle(SemanticTokens.dangerAccent)
                    }
                }
                .padding(16)
            }
            Divider()
            footerBar
        }
        .frame(width: 780, height: 560)
        .background(SemanticTokens.windowBackground)
    }

    private var headerBar: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Label("新建表", systemImage: "tablecells.badge.ellipsis")
                .font(.headline)
            EnvironmentBadge(tag: environmentTag, safetyProfile: safetyProfile, isDemoData: false)
            Text(schema.map { "\(database).\($0)" } ?? database)
                .font(.caption.monospaced())
                .foregroundStyle(SemanticTokens.secondaryText)
            Spacer()
            if safetyProfile == .readOnlyGuard {
                Text("只读护栏已阻止建表")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.warningAccent)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }

    private var tableMetaSection: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            HStack(spacing: SemanticTokens.spacingMD) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("表名 *").font(.caption).foregroundStyle(SemanticTokens.secondaryText)
                    TextField("例如：audit_events", text: $tableName)
                        .textFieldStyle(.roundedBorder)
                }
                VStack(alignment: .leading, spacing: 4) {
                    Text("表注释").font(.caption).foregroundStyle(SemanticTokens.secondaryText)
                    TextField("可选", text: $tableComment)
                        .textFieldStyle(.roundedBorder)
                }
                if dialect == .mysql84 {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("引擎").font(.caption).foregroundStyle(SemanticTokens.secondaryText)
                        TextField("InnoDB", text: $engine)
                            .textFieldStyle(.roundedBorder)
                            .frame(width: 96)
                    }
                    VStack(alignment: .leading, spacing: 4) {
                        Text("字符集").font(.caption).foregroundStyle(SemanticTokens.secondaryText)
                        TextField("utf8mb4", text: $charset)
                            .textFieldStyle(.roundedBorder)
                            .frame(width: 96)
                    }
                }
            }
        }
    }

    private var columnsSection: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            HStack {
                Text("列定义（\(columns.count)）")
                    .font(.subheadline.weight(.medium))
                Spacer()
                Button {
                    columns.append(
                        AppDraftCreateColumn(
                            name: "col_\(columns.count + 1)",
                            dataType: dialect == .mysql84 ? "varchar(64)" : "text"
                        )
                    )
                } label: {
                    Label("添加列", systemImage: "plus")
                }
                .controlSize(.small)
            }

            VStack(spacing: 6) {
                ForEach($columns) { $col in
                    HStack(spacing: 6) {
                        TextField("列名", text: $col.name)
                            .textFieldStyle(.roundedBorder)
                            .frame(width: 140)
                        TextField("类型", text: $col.dataType)
                            .textFieldStyle(.roundedBorder)
                            .frame(width: 130)
                        Toggle("PK", isOn: $col.isPrimaryKey)
                            .toggleStyle(.checkbox)
                            .font(.caption)
                        Toggle("自增", isOn: $col.autoIncrementOrIdentity)
                            .toggleStyle(.checkbox)
                            .font(.caption)
                        Toggle("可空", isOn: $col.nullable)
                            .toggleStyle(.checkbox)
                            .font(.caption)
                            .disabled(col.isPrimaryKey)
                        TextField(
                            "注释",
                            text: Binding(
                                get: { col.comment ?? "" },
                                set: { col.comment = $0.isEmpty ? nil : $0 }
                            )
                        )
                        .textFieldStyle(.roundedBorder)
                        Button {
                            columns.removeAll { $0.id == col.id }
                        } label: {
                            Image(systemName: "trash")
                                .foregroundStyle(SemanticTokens.secondaryText)
                        }
                        .buttonStyle(.plain)
                        .disabled(columns.count <= 1)
                    }
                }
            }
            .padding(10)
            .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 8))
        }
    }

    private var ddlPreviewSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("DDL 预览").font(.subheadline.weight(.medium))
                Spacer()
                if case let .success(plan) = previewResult {
                    Button {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(plan.combinedSql, forType: .string)
                    } label: {
                        Label("复制 DDL", systemImage: "doc.on.doc")
                    }
                    .controlSize(.small)
                }
            }
            switch previewResult {
            case let .success(plan):
                ReadOnlySqlCodeView(text: plan.combinedSql, dialect: dialect, wordWrap: true)
                    .frame(height: 140)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                    .overlay(
                        RoundedRectangle(cornerRadius: 6)
                            .strokeBorder(SemanticTokens.separator, lineWidth: 0.75)
                    )
                Text(plan.transactionNotice)
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
            case let .failure(err):
                Text(err.localizedDescription)
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.warningAccent)
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 6))
            }
        }
    }

    private var protectedConfirmSection: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "shield.lefthalf.filled")
                .foregroundStyle(SemanticTokens.warningAccent)
            Text("Protected 环境二次核对：请输入目标库名「\(database)」")
                .font(.caption)
            TextField(database, text: $protectedConfirmText)
                .textFieldStyle(.roundedBorder)
                .frame(width: 180)
        }
        .padding(10)
        .background(SemanticTokens.warningAccent.opacity(0.1), in: RoundedRectangle(cornerRadius: 6))
    }

    private var footerBar: some View {
        HStack {
            Spacer()
            Button("取消", action: onDismiss)
                .keyboardShortcut(.cancelAction)
            Button {
                submitCreate()
            } label: {
                if isSubmitting {
                    ProgressView().controlSize(.small)
                } else {
                    Text("创建到「\(environmentTag.name)」")
                }
            }
            .buttonStyle(.borderedProminent)
            .disabled(!canSubmit)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
    }

    private func submitCreate() {
        isSubmitting = true
        errorMessage = nil
        let draft = currentDraft
        let confirm = requiresProtectedConfirm ? protectedConfirmText : nil
        Task {
            let result = await onCreateTable(draft, confirm)
            isSubmitting = false
            switch result {
            case .success:
                onDismiss()
            case let .failure(err):
                errorMessage = err.localizedDescription
            }
        }
    }
}
