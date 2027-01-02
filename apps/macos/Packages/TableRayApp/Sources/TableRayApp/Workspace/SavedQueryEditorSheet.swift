import SwiftUI

/// Lightweight modal sheet for creating or editing a persisted saved query
/// (`docs/sidebar-queries-history-design.md §4.4`).
public struct SavedQueryEditorSheet: View {
    public let existingId: String?
    public let connectionId: String
    public let dialect: AppEngineKind
    public let availableDatabases: [String]
    public let initialTitle: String
    public let initialSql: String
    public let initialDatabase: String?
    public let initialSchema: String?
    public let initialIsGlobal: Bool
    public let initialIsPinned: Bool
    public let onSave: (AppSavedQueryDraft) -> Void
    public let onCancel: () -> Void

    @State private var title: String
    @State private var databaseName: String
    @State private var isGlobalScope: Bool
    @State private var isPinned: Bool
    @State private var sqlText: String

    public init(
        existingId: String? = nil,
        connectionId: String,
        dialect: AppEngineKind,
        availableDatabases: [String],
        initialTitle: String,
        initialSql: String,
        initialDatabase: String? = nil,
        initialSchema: String? = nil,
        initialIsGlobal: Bool = false,
        initialIsPinned: Bool = false,
        onSave: @escaping (AppSavedQueryDraft) -> Void,
        onCancel: @escaping () -> Void
    ) {
        self.existingId = existingId
        self.connectionId = connectionId
        self.dialect = dialect
        self.availableDatabases = availableDatabases
        self.initialTitle = initialTitle
        self.initialSql = initialSql
        self.initialDatabase = initialDatabase
        self.initialSchema = initialSchema
        self.initialIsGlobal = initialIsGlobal
        self.initialIsPinned = initialIsPinned
        self.onSave = onSave
        self.onCancel = onCancel
        _title = State(initialValue: initialTitle)
        _databaseName = State(initialValue: initialDatabase ?? "")
        _isGlobalScope = State(initialValue: initialIsGlobal)
        _isPinned = State(initialValue: initialIsPinned)
        _sqlText = State(initialValue: initialSql)
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            Text(existingId == nil ? "收藏查询" : "编辑收藏查询")
                .font(.headline)

            Form {
                TextField("收藏名称", text: $title)
                Picker("归属范围", selection: $isGlobalScope) {
                    Text("仅当前连接").tag(false)
                    Text("同方言通用（\(dialect.rawValue)）").tag(true)
                }
                if !isGlobalScope {
                    Picker("推荐目标库", selection: $databaseName) {
                        Text("沿用当前活跃库").tag("")
                        ForEach(availableDatabases, id: \.self) { dbName in
                            Text(dbName).tag(dbName)
                        }
                    }
                }
                Toggle("置顶显示", isOn: $isPinned)
            }
            .formStyle(.grouped)
            .scrollDisabled(true)

            VStack(alignment: .leading, spacing: 4) {
                Text("SQL 正文（本地收藏，打开时绝不自动执行）")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
                TextEditor(text: $sqlText)
                    .font(.system(size: 12, design: .monospaced))
                    .frame(height: 110)
                    .overlay(
                        RoundedRectangle(cornerRadius: 6)
                            .strokeBorder(SemanticTokens.separator.opacity(0.6), lineWidth: 0.5)
                    )
            }

            HStack {
                Spacer()
                Button("取消", role: .cancel, action: onCancel)
                    .keyboardShortcut(.cancelAction)
                Button(existingId == nil ? "保存收藏" : "更新收藏") {
                    let draft = AppSavedQueryDraft(
                        savedQueryId: existingId,
                        connectionId: isGlobalScope ? nil : connectionId,
                        engineKind: dialect,
                        title: title.trimmingCharacters(in: .whitespacesAndNewlines),
                        databaseName: isGlobalScope || databaseName.isEmpty ? nil : databaseName,
                        schemaName: isGlobalScope ? nil : initialSchema,
                        sqlText: sqlText,
                        folderName: "",
                        isPinned: isPinned
                    )
                    onSave(draft)
                }
                .buttonStyle(.borderedProminent)
                .disabled(title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(16)
        .frame(width: 440)
    }
}
