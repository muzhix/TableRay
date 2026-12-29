import SwiftUI

/// Independent macOS sheet for editing table-level properties (`表名 / 表注释 / 存储引擎 / 默认字符集 / 默认排序规则 /
/// CONVERT TO / 行格式 / AUTO_INCREMENT`), launched from the left sidebar context menu, table footer summary,
/// or schema inspector (`docs/structure-grid-and-table-properties-design.md §5.3`).
public struct TablePropertiesEditSheet: View {
    public let snapshot: AppTableSchemaSnapshot
    public let profile: AppConnectionProfile
    public let isApplying: Bool
    public let applyError: String?
    public let onPreviewPlan: (AppDraftAlterTable) -> Result<AppSingleTableDdlPlan, Error>
    public let onApplyAllowed: (AppDraftAlterTable, String?) -> Void
    public let onOpenInSqlTab: (String) -> Void
    public let onClose: () -> Void

    @State var tableName: String
    @State var tableComment: String
    @State var engine: String
    @State var charset: String
    @State var collation: String
    @State var convertExistingColumns: Bool = false
    @State var rowFormat: String
    @State var autoIncrementText: String
    @State var protectedConfirmInput: String = ""
    @State var previewPlan: AppSingleTableDdlPlan?
    @State var previewError: String?

    public init(
        snapshot: AppTableSchemaSnapshot,
        profile: AppConnectionProfile,
        isApplying: Bool,
        applyError: String?,
        onPreviewPlan: @escaping (AppDraftAlterTable) -> Result<AppSingleTableDdlPlan, Error>,
        onApplyAllowed: @escaping (AppDraftAlterTable, String?) -> Void,
        onOpenInSqlTab: @escaping (String) -> Void,
        onClose: @escaping () -> Void
    ) {
        self.snapshot = snapshot
        self.profile = profile
        self.isApplying = isApplying
        self.applyError = applyError
        self.onPreviewPlan = onPreviewPlan
        self.onApplyAllowed = onApplyAllowed
        self.onOpenInSqlTab = onOpenInSqlTab
        self.onClose = onClose
        _tableName = State(initialValue: snapshot.identity.objectName)
        _tableComment = State(initialValue: snapshot.comment ?? "")
        if case let .mysql(origEngine, origCharset, origCollation, origRowFormat, autoInc, _) = snapshot.tableMeta {
            let resolvedCs = origCharset ?? "utf8mb4"
            _engine = State(initialValue: origEngine ?? "InnoDB")
            _charset = State(initialValue: resolvedCs)
            _collation = State(
                initialValue: origCollation ?? SchemaCharsetCatalog.mysqlDefaultCollation(forCharset: resolvedCs)
            )
            _rowFormat = State(initialValue: (origRowFormat ?? "DYNAMIC").uppercased())
            _autoIncrementText = State(initialValue: autoInc.map(String.init) ?? "")
        } else {
            _engine = State(initialValue: "")
            _charset = State(initialValue: "")
            _collation = State(initialValue: "")
            _rowFormat = State(initialValue: "")
            _autoIncrementText = State(initialValue: "")
        }
    }

    var canEdit: Bool {
        profile.safetyProfile != .readOnlyGuard
    }

    private var currentAlterDraft: AppDraftAlterTable? {
        SchemaCharsetCatalog.buildTableAlterDraft(
            snapshot: snapshot,
            input: TablePropertiesFormInput(
                newName: tableName,
                comment: tableComment,
                engine: engine,
                charset: charset,
                collation: collation,
                convertExistingColumns: convertExistingColumns,
                rowFormat: rowFormat,
                autoIncrementText: autoIncrementText
            )
        )
    }

    public var body: some View {
        VStack(spacing: 0) {
            headerBar
            Divider()
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    basicInfoSection
                    Divider()
                    if snapshot.dialect == .mysql84 {
                        mysqlStorageSection
                    } else {
                        postgresMetaSection
                    }
                    if previewPlan != nil || previewError != nil {
                        Divider()
                        ddlPreviewSection
                    }
                    if let applyError, !applyError.isEmpty {
                        errorBanner(applyError)
                    }
                }
                .padding(16)
            }
            Divider()
            footerBar
        }
        .frame(width: 560, height: snapshot.dialect == .mysql84 ? 610 : 450)
        .background(SemanticTokens.windowBackground)
        .onChange(of: currentAlterDraft, initial: true) { _, newDraft in
            refreshPreview(for: newDraft)
        }
    }

    private var headerBar: some View {
        HStack(spacing: 8) {
            Image(systemName: "slider.horizontal.3")
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(SemanticTokens.environmentDev)
            VStack(alignment: .leading, spacing: 1) {
                Text("编辑表属性")
                    .font(.system(size: 13, weight: .semibold))
                Text(verbatim: qualifiedTableLabel)
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
            Spacer()
            EnvironmentBadge(
                tag: profile.environmentTag,
                safetyProfile: profile.safetyProfile,
                isDemoData: false
            )
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(SemanticTokens.subtleSurface)
    }

    private var basicInfoSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            sectionTitle("基本信息")
            formRow("表名") {
                TextField("表名", text: $tableName)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12, design: .monospaced))
                    .disabled(!canEdit)
            }
            formRow("表注释") {
                TextField("表注释（留空则清空）", text: $tableComment, axis: .vertical)
                    .textFieldStyle(.roundedBorder)
                    .lineLimit(2 ... 4)
                    .font(.system(size: 12))
                    .disabled(!canEdit)
            }
        }
    }

    private var footerBar: some View {
        let draft = currentAlterDraft
        let isAllowed = previewPlan?.eligibility == .executableAllowed && canEdit
        let needsConfirm = profile.safetyProfile == .protected
        let confirmOk = !needsConfirm || protectedConfirmInput.trimmingCharacters(in: .whitespacesAndNewlines)
            == snapshot.identity.database

        return HStack(spacing: 8) {
            Button("取消", action: onClose)
                .keyboardShortcut(.escape, modifiers: [])
            Spacer()
            if let sql = previewPlan?.combinedSql, !sql.isEmpty {
                Button("在 SQL 标签打开") {
                    onOpenInSqlTab(sql)
                }
                .disabled(isApplying)
            }
            if isAllowed, let draft {
                Button {
                    onApplyAllowed(draft, needsConfirm ? protectedConfirmInput : nil)
                } label: {
                    if isApplying {
                        ProgressView().controlSize(.small)
                    } else {
                        Text("应用到「\(profile.environmentTag.name)」")
                    }
                }
                .buttonStyle(.borderedProminent)
                .disabled(isApplying || !confirmOk)
            } else if let sql = previewPlan?.combinedSql, !sql.isEmpty {
                Button("在 SQL 标签打开 DDL") {
                    onOpenInSqlTab(sql)
                }
                .buttonStyle(.borderedProminent)
                .disabled(isApplying)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(SemanticTokens.subtleSurface)
    }

    private var qualifiedTableLabel: String {
        if let schema = snapshot.identity.schema, !schema.isEmpty {
            return "\(snapshot.identity.database).\(schema).\(snapshot.identity.objectName)"
        }
        return "\(snapshot.identity.database).\(snapshot.identity.objectName)"
    }

    private func refreshPreview(for draft: AppDraftAlterTable?) {
        guard let draft, !draft.isEmpty else {
            previewPlan = nil
            previewError = nil
            return
        }
        switch onPreviewPlan(draft) {
        case let .success(plan):
            previewPlan = plan
            previewError = nil
        case let .failure(error):
            previewPlan = nil
            previewError = error.localizedDescription
        }
    }
}
