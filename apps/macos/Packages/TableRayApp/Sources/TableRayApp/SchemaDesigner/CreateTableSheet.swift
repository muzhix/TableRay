import AppKit
import SwiftUI

/// Modal sheet for creating a new simple table (`blueprint.md §7.2`, `M4-03`/`M4-08`).
/// Built on `AppModalSheetScaffold` with aligned column headers, dialect type presets,
/// default-value editing, MySQL charset/collation pickers, and PK/auto-increment NOT NULL sync.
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

    @State var tableName = ""
    @State var tableComment = ""
    @State var engine = "InnoDB"
    @State var charset = "utf8mb4"
    @State var collation = "utf8mb4_0900_ai_ci"
    @State var columns: [AppDraftCreateColumn]
    @State var protectedConfirmText = ""
    @State var isSubmitting = false
    @State var errorMessage: String?
    @State var didCopyDdl = false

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
        _columns = State(initialValue: [
            AppDraftCreateColumn(
                name: "id",
                dataType: "bigint",
                nullable: false,
                isPrimaryKey: true,
                autoIncrementOrIdentity: true
            ),
            AppDraftCreateColumn(
                name: "name",
                dataType: dialect == .mysql84 ? "varchar(64)" : "text",
                nullable: false,
                isPrimaryKey: false,
                autoIncrementOrIdentity: false
            ),
        ])
    }

    var currentDraft: AppCreateTableDraft {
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
            collation: dialect == .mysql84 && !collation.isEmpty ? collation : nil,
            columns: columns
        )
    }

    var previewResult: Result<AppSingleTableDdlPlan, Error> {
        onPreviewPlan(currentDraft)
    }

    var requiresProtectedConfirm: Bool {
        safetyProfile == .protected
    }

    var canSubmit: Bool {
        guard !isSubmitting, safetyProfile != .readOnlyGuard, case .success = previewResult else { return false }
        if requiresProtectedConfirm {
            return protectedConfirmText.trimmingCharacters(in: .whitespacesAndNewlines) == database
        }
        return true
    }

    public var body: some View {
        AppModalSheetScaffold(
            title: "新建表",
            subtitle: schema.map { "\(database).\($0)" } ?? database,
            systemImage: "tablecells.badge.ellipsis",
            headerTrailing: {
                EnvironmentBadge(
                    tag: environmentTag,
                    safetyProfile: safetyProfile,
                    isDemoData: false
                )
            },
            content: {
                if safetyProfile == .readOnlyGuard {
                    AppInlineCallout(
                        "当前连接启用了「只读护栏」，已阻止在目标库创建新表。",
                        systemImage: "lock.fill",
                        color: SemanticTokens.warningAccent
                    )
                }
                tableMetaSection
                columnsSection
                ddlPreviewSection
                if requiresProtectedConfirm {
                    protectedConfirmSection
                }
            },
            footerLeading: {
                if let errorMessage {
                    HStack(spacing: 5) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .font(.system(size: 11))
                            .foregroundStyle(SemanticTokens.dangerAccent)
                        Text(errorMessage)
                            .font(.system(size: 11.5))
                            .foregroundStyle(SemanticTokens.dangerAccent)
                            .lineLimit(2)
                    }
                } else {
                    Text("低风险建表 · 建表前自动校验防重，成功后刷新对象树并打开新表")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                        .lineLimit(1)
                }
            },
            footerTrailing: {
                Button("取消", role: .cancel, action: onDismiss)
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
        )
        .frame(width: 820, height: 590)
    }

    func submitCreate() {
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
