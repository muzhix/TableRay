import SwiftUI

/// Independent macOS sheet for editing table-level properties (`表名 / 表注释 / 存储引擎 / 默认字符集 / 默认排序规则 /
/// CONVERT TO / 行格式 / AUTO_INCREMENT`) with in-place risk-tiered confirmation and zero SQL-tab handoff
/// (`docs/schema-apply-and-ddl-preview-redesign.md §4`).
public struct TablePropertiesEditSheet: View {
    public let snapshot: AppTableSchemaSnapshot
    public let profile: AppConnectionProfile
    public let capabilityMatrix: AppCapabilityMatrix?
    public let isApplying: Bool
    public let applyError: String?
    public let onPreviewPlan: (AppDraftAlterTable) -> Result<AppSingleTableDdlPlan, Error>
    public let onApply: (AppDraftAlterTable, String?, Bool) -> Void
    public let onClose: () -> Void

    @State var tableName: String
    @State var tableComment: String
    @State var engine: String
    @State var charset: String
    @State var collation: String
    @State var convertExistingColumns: Bool = false
    @State var rowFormat: String
    @State var autoIncrementText: String
    @State var riskConfirmed: Bool = false
    @State var protectedConfirmInput: String = ""
    @State var didCopyDdl: Bool = false
    @State var previewPlan: AppSingleTableDdlPlan?
    @State var previewError: String?

    public init(
        snapshot: AppTableSchemaSnapshot,
        profile: AppConnectionProfile,
        capabilityMatrix: AppCapabilityMatrix? = nil,
        isApplying: Bool,
        applyError: String?,
        onPreviewPlan: @escaping (AppDraftAlterTable) -> Result<AppSingleTableDdlPlan, Error>,
        onApply: @escaping (AppDraftAlterTable, String?, Bool) -> Void,
        onClose: @escaping () -> Void
    ) {
        self.snapshot = snapshot
        self.profile = profile
        self.capabilityMatrix = capabilityMatrix
        self.isApplying = isApplying
        self.applyError = applyError
        self.onPreviewPlan = onPreviewPlan
        self.onApply = onApply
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
        if let matrix = capabilityMatrix {
            return matrix.singleTableDdl.allowsDdlDraft
        }
        return profile.safetyProfile != .readOnlyGuard
    }

    var canExecuteDdl: Bool {
        if let matrix = capabilityMatrix {
            return matrix.singleTableDdl.isExecutableOrVerifiable
        }
        return profile.safetyProfile != .readOnlyGuard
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
                    if snapshot.engineKind == .mysql {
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
        .frame(width: 580, height: snapshot.engineKind == .mysql ? 630 : 470)
        .background(SemanticTokens.windowBackground)
        .onChange(of: currentAlterDraft, initial: true) { _, newDraft in
            riskConfirmed = false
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
        let canExecutePlan = previewPlan != nil && previewPlan?.eligibility != .blockedByPolicy && canExecuteDdl
        let needsRiskCheck = previewPlan?.eligibility == .confirmRequired
        let needsProtected = profile.safetyProfile == .protected
        let riskOk = !needsRiskCheck || riskConfirmed
        let protectedOk = !needsProtected
            || protectedConfirmInput.trimmingCharacters(in: .whitespacesAndNewlines) == snapshot.identity.database
        let buttonTitle = needsRiskCheck ? "确认执行" : "提交修改"

        return HStack(spacing: 8) {
            Button("取消", action: onClose)
                .keyboardShortcut(.escape, modifiers: [])
            Spacer()
            if canExecutePlan, let draft {
                Button {
                    onApply(draft, needsProtected ? protectedConfirmInput : nil, riskConfirmed)
                } label: {
                    if isApplying {
                        ProgressView().controlSize(.small)
                    } else {
                        Text(buttonTitle)
                    }
                }
                .buttonStyle(.borderedProminent)
                .tint(previewPlan?.overallRisk == .high ? SemanticTokens.dangerAccent : nil)
                .disabled(isApplying || !riskOk || !protectedOk)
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
