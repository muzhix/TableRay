import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Mutually exclusive export scope choice shown in natural language (`blueprint.md §8.1–§8.2`).
public enum ExportScopeChoice: String, CaseIterable, Identifiable, Sendable {
    case selection
    case loadedBuffer
    case fullQuery
    case multiTable

    public var id: String { rawValue }
}

/// Complete user-confirmed export payload submitted by `ExportSheetView`.
public struct ExportSubmissionRequest: Sendable, Equatable {
    public let scopeChoice: ExportScopeChoice
    public let format: AppExportFormat
    public let destinationURL: URL
    public let selectedColumns: [String]?
    public let selectedMultiTables: [AppObjectIdentity]
    public let consistentSnapshot: Bool
    public let continueOnTableError: Bool
}

/// Progressive CSV / JSON / SQL streaming atomic export sheet (`T06` export & `ADR-0013`).
public struct ExportSheetView: View {
    public let engine: EngineClient
    public let targetLabel: String
    public let engineKind: AppEngineKind
    public let environmentTag: EnvironmentTag?
    public let safetyProfile: AppSafetyProfile
    public let availableColumns: [AppColumnMeta]
    public let selectionRowCount: Int
    public let unloadedCellCount: Int
    public let loadedRowCount: Int
    public let isLoadedTruncated: Bool
    public let fullQueryDisplaySql: String?
    public let supportsFullExport: Bool
    public let multiTables: [AppObjectIdentity]
    public let onCancel: () -> Void
    public let onStartExport: (ExportSubmissionRequest) -> Void

    @State var scopeChoice: ExportScopeChoice
    @State var formatKind: FormatKind
    @State var csvMode: AppCsvExportMode = .rfc4180Lossless
    @State var csvDelimiter: DelimiterChoice = .comma
    @State var customDelimiter = "|"
    @State var csvEncoding: AppTextFileEncoding = .utf8
    @State var csvLineEnding: AppLineEnding = .crlf
    @State var binaryEncoding: AppBinaryEncoding = .hexPrefixed
    @State var nullSentinelKind: NullSentinelChoice = .emptyUnquoted
    @State var customNullToken = "\\N"
    @State var includeHeader = true
    @State var jsonStyle: AppJsonExportStyle = .jsonArray
    @State var jsonPrettyPrint = false
    @State var preserveBigNumbers = true
    @State var sqlContent: AppSqlDumpContent = .structureAndData
    @State var sqlInsertKind: SqlInsertChoice = .extended
    @State var sqlIncludeColumnNames = true
    @State var sqlIncludeDropTable = false
    @State var sqlDropCascade = false
    @State var sqlWrapTransaction = true
    @State var sqlDisableFkChecks: Bool
    @State var sqlSyncSeqOrAi = true
    @State var sqlIncludeIndexes = true
    @State var sqlOverrideTableName = ""
    @State var sqlLineEnding: AppLineEnding = .unixLf
    @State var consistentSnapshot = true
    @State var continueOnTableError = false
    @State var showAdvancedOptions = false
    @State var showColumnProjection = false
    @State var checkedColumnNames: Set<String>
    @State var checkedMultiTableIds: Set<String>
    @State var confirmedSqlReexec = false

    enum FormatKind: String, CaseIterable, Identifiable {
        case csv = "CSV / 文本"
        case json = "JSON"
        case sql = "SQL 脚本"
        var id: String { rawValue }
    }

    enum DelimiterChoice: String, CaseIterable, Identifiable {
        case comma = "逗号 (,)"
        case tab = "制表符 (Tab)"
        case semicolon = "分号 (;)"
        case custom = "自定义"
        var id: String { rawValue }
    }

    enum NullSentinelChoice: String, CaseIterable, Identifiable {
        case emptyUnquoted = "未加引号空字段"
        case backslashN = "\\N"
        case custom = "自定义"
        var id: String { rawValue }
    }

    enum SqlInsertChoice: String, CaseIterable, Identifiable {
        case extended = "批量多行 INSERT (500 行/条)"
        case singleRow = "逐行单条 INSERT"
        case insertIgnore = "容错忽略冲突 INSERT"
        var id: String { rawValue }
    }

    public init(
        engine: EngineClient,
        targetLabel: String,
        engineKind: AppEngineKind = .mysql,
        environmentTag: EnvironmentTag? = nil,
        safetyProfile: AppSafetyProfile = .standard,
        availableColumns: [AppColumnMeta] = [],
        selectionRowCount: Int,
        unloadedCellCount: Int = 0,
        loadedRowCount: Int,
        isLoadedTruncated: Bool,
        fullQueryDisplaySql: String?,
        supportsFullExport: Bool,
        multiTables: [AppObjectIdentity] = [],
        initialFormatIsSql: Bool = false,
        onCancel: @escaping () -> Void,
        onStartExport: @escaping (ExportSubmissionRequest) -> Void
    ) {
        self.engine = engine
        self.targetLabel = targetLabel
        self.engineKind = engineKind
        self.environmentTag = environmentTag
        self.safetyProfile = safetyProfile
        self.availableColumns = availableColumns
        self.selectionRowCount = selectionRowCount
        self.unloadedCellCount = unloadedCellCount
        self.loadedRowCount = loadedRowCount
        self.isLoadedTruncated = isLoadedTruncated
        self.fullQueryDisplaySql = fullQueryDisplaySql
        self.supportsFullExport = supportsFullExport
        self.multiTables = multiTables
        self.onCancel = onCancel
        self.onStartExport = onStartExport
        let initialScope: ExportScopeChoice = if !multiTables.isEmpty {
            .multiTable
        } else if selectionRowCount > 0 {
            .selection
        } else if loadedRowCount > 0 {
            .loadedBuffer
        } else {
            .fullQuery
        }
        _scopeChoice = State(initialValue: initialScope)
        _formatKind = State(initialValue: (initialFormatIsSql || !multiTables.isEmpty) ? .sql : .csv)
        _sqlDisableFkChecks = State(initialValue: engineKind.defaultDisableForeignKeyChecks)
        _checkedColumnNames = State(initialValue: Set(availableColumns.map(\.name)))
        _checkedMultiTableIds = State(initialValue: Set(multiTables.map(Self.tableKey)))
    }

    public var body: some View {
        let format = currentExportFormat
        let sample = engine.previewExportSample(format: format)

        AppModalSheetScaffold(
            title: multiTables.isEmpty ? "导出数据（流式原子落盘）" : "多表批量导出 SQL",
            subtitle: targetLabel,
            systemImage: "square.and.arrow.up",
            headerTrailing: {
                if let environmentTag {
                    EnvironmentBadge(
                        tag: environmentTag,
                        safetyProfile: safetyProfile,
                        isDemoData: false
                    )
                }
            },
            content: {
                if !multiTables.isEmpty {
                    multiTableSection
                } else {
                    scopeSection
                }
                formatSection
                if !availableColumns.isEmpty, multiTables.isEmpty, formatKind != .sql || sqlContent != .structureOnly {
                    columnProjectionSection
                }
                previewSection(sample: sample)
            },
            footerLeading: {
                HStack(spacing: 5) {
                    Image(systemName: "lock.shield")
                        .font(.system(size: 11))
                    Text("只读不锁表 · 同目录临时文件原子落盘")
                        .font(.system(size: 11))
                }
                .foregroundStyle(SemanticTokens.secondaryText)
            },
            footerTrailing: {
                Button("取消", role: .cancel, action: onCancel)
                    .keyboardShortcut(.cancelAction)
                Button("选择路径并导出…") {
                    presentSavePanel(format: format)
                }
                .buttonStyle(.borderedProminent)
                .disabled(!canExport)
            }
        )
        .frame(width: 660, height: preferredSheetHeight)
    }

    static func tableKey(_ identity: AppObjectIdentity) -> String {
        identity.schema.map { "\(identity.database).\($0).\(identity.objectName)" }
            ?? "\(identity.database).\(identity.objectName)"
    }
}
