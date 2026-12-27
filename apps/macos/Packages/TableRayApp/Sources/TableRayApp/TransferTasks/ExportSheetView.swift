import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Mutually exclusive export scope choice shown in natural language (`blueprint.md §8.1–§8.2`).
public enum ExportScopeChoice: String, CaseIterable, Identifiable, Sendable {
    case selection
    case loadedBuffer
    case fullQuery

    public var id: String { rawValue }
}

/// CSV / JSON streaming atomic export configuration sheet (`T06` export).
///
/// Enforces:
/// - Explicit natural-language scope labels (never labels truncated buffers as full).
/// - Never silently re-runs arbitrary hand-written SQL (displays full SQL + requires explicit confirmation).
/// - Live preview of `NULL`, `""`, formula escaping, and negative decimal fidelity.
/// - System `NSSavePanel` path authorization before passing path to Rust engine.
public struct ExportSheetView: View {
    public let engine: EngineClient
    public let targetLabel: String
    public let selectionRowCount: Int
    public let loadedRowCount: Int
    public let isLoadedTruncated: Bool
    public let fullQueryDisplaySql: String?
    public let supportsFullExport: Bool
    public let onCancel: () -> Void
    public let onStartExport: (ExportScopeChoice, AppExportFormat, URL) -> Void

    @State private var scopeChoice: ExportScopeChoice
    @State private var formatKind: FormatKind = .csv
    @State private var csvMode: AppCsvExportMode = .rfc4180Lossless
    @State private var nullSentinelKind: NullSentinelChoice = .emptyUnquoted
    @State private var customNullToken = "\\N"
    @State private var includeHeader = true
    @State private var jsonStyle: AppJsonExportStyle = .jsonArray
    @State private var preserveBigNumbers = true
    @State private var confirmedSqlReexec = false

    private enum FormatKind: String, CaseIterable, Identifiable {
        case csv = "CSV"
        case json = "JSON"
        var id: String { rawValue }
    }

    private enum NullSentinelChoice: String, CaseIterable, Identifiable {
        case emptyUnquoted = "未加引号空字段"
        case backslashN = "\\N"
        case custom = "自定义"
        var id: String { rawValue }
    }

    public init(
        engine: EngineClient,
        targetLabel: String,
        selectionRowCount: Int,
        loadedRowCount: Int,
        isLoadedTruncated: Bool,
        fullQueryDisplaySql: String?,
        supportsFullExport: Bool,
        onCancel: @escaping () -> Void,
        onStartExport: @escaping (ExportScopeChoice, AppExportFormat, URL) -> Void
    ) {
        self.engine = engine
        self.targetLabel = targetLabel
        self.selectionRowCount = selectionRowCount
        self.loadedRowCount = loadedRowCount
        self.isLoadedTruncated = isLoadedTruncated
        self.fullQueryDisplaySql = fullQueryDisplaySql
        self.supportsFullExport = supportsFullExport
        self.onCancel = onCancel
        self.onStartExport = onStartExport
        _scopeChoice = State(initialValue: selectionRowCount > 0 ? .selection : .loadedBuffer)
    }

    public var body: some View {
        let format = currentExportFormat
        let sample = engine.previewExportSample(format: format)

        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("导出数据（流式原子落盘）")
                        .font(.headline)
                    Text(verbatim: targetLabel)
                        .font(.caption.monospaced())
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
                Spacer()
            }

            Divider()

            scopeSection
            formatSection
            previewSection(sample: sample)

            Divider()

            HStack {
                Text("导出先写入同目录 0600 临时文件，完成后原子更名；取消或磁盘满零损毁已有文件")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Spacer()
                Button("取消", role: .cancel, action: onCancel)
                    .keyboardShortcut(.cancelAction)
                Button("选择路径并导出…") {
                    presentSavePanel(format: format)
                }
                .buttonStyle(.borderedProminent)
                .disabled(!canExport)
            }
        }
        .padding(SemanticTokens.spacingLG)
        .frame(width: 640, height: 590)
    }

    private var scopeSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("导出范围（三选一互斥）")
                .font(.callout.weight(.semibold))
            Picker("", selection: $scopeChoice) {
                Text("当前选中 \(selectionRowCount) 行")
                    .tag(ExportScopeChoice.selection)
                Text(
                    isLoadedTruncated
                        ? "当前已读 \(loadedRowCount) 行（结果已截断，非全量）"
                        : "当前已读结果 \(loadedRowCount) 行"
                )
                .tag(ExportScopeChoice.loadedBuffer)
                if supportsFullExport {
                    Text("发起全量流式读取导出（无分页上限）")
                        .tag(ExportScopeChoice.fullQuery)
                }
            }
            .pickerStyle(.radioGroup)
            .labelsHidden()

            if scopeChoice == .fullQuery, let sql = fullQueryDisplaySql {
                VStack(alignment: .leading, spacing: 6) {
                    Text("全量导出将重新向目标库执行以下只读 SQL，请核对后显式确认：")
                        .font(.caption.weight(.medium))
                        .foregroundStyle(SemanticTokens.warningAccent)
                    ScrollView {
                        Text(verbatim: sql)
                            .font(.caption.monospaced())
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(6)
                    }
                    .frame(maxHeight: 68)
                    .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 6))
                    Toggle("我已核对目标环境与上述 SQL，确认发起全量只读流式导出", isOn: $confirmedSqlReexec)
                        .font(.caption)
                }
            }
        }
    }

    private var formatSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Picker("格式", selection: $formatKind) {
                ForEach(FormatKind.allCases) { kind in
                    Text(kind.rawValue).tag(kind)
                }
            }
            .pickerStyle(.segmented)
            .frame(width: 180)

            if formatKind == .csv {
                HStack(spacing: SemanticTokens.spacingMD) {
                    Picker("CSV 模式", selection: $csvMode) {
                        Text("RFC 4180 原始无损交换（默认）").tag(AppCsvExportMode.rfc4180Lossless)
                        Text("电子表格安全转义（防公式注入）").tag(AppCsvExportMode.spreadsheetSafe)
                    }
                    Toggle("包含表头", isOn: $includeHeader)
                }
                HStack(spacing: SemanticTokens.spacingMD) {
                    Picker("NULL 哨兵", selection: $nullSentinelKind) {
                        ForEach(NullSentinelChoice.allCases) { item in
                            Text(item.rawValue).tag(item)
                        }
                    }
                    .frame(width: 240)
                    if nullSentinelKind == .custom {
                        TextField("例如 \\N 或 NULL", text: $customNullToken)
                            .textFieldStyle(.roundedBorder)
                            .frame(width: 120)
                    }
                }
            } else {
                HStack(spacing: SemanticTokens.spacingMD) {
                    Picker("JSON 布局", selection: $jsonStyle) {
                        Text("标准 JSON 数组 ([...])").tag(AppJsonExportStyle.jsonArray)
                        Text("NDJSON (每行一条 JSON)").tag(AppJsonExportStyle.ndjson)
                    }
                    Toggle("大整数/高精度小数字符串保真", isOn: $preserveBigNumbers)
                }
            }
        }
    }

    private func previewSection(sample: AppExportPreviewSample) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("编码语义实时预览（含 NULL、空串 \"\"、公式文本、负小数与 UInt64 最大值）")
                .font(.caption.weight(.semibold))
                .foregroundStyle(SemanticTokens.secondaryText)
            ScrollView {
                Text(verbatim: sample.previewText)
                    .font(.caption.monospaced())
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(8)
            }
            .frame(height: 108)
            .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 6))

            ForEach(sample.warnings, id: \.self) { warning in
                HStack(alignment: .top, spacing: 6) {
                    Image(systemName: "info.circle.fill")
                        .foregroundStyle(SemanticTokens.warningAccent)
                    Text(warning)
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.secondaryText)
                }
            }
        }
    }

    private var currentExportFormat: AppExportFormat {
        switch formatKind {
        case .csv:
            let sentinel: AppCsvNullSentinel = switch nullSentinelKind {
            case .emptyUnquoted: .emptyUnquoted
            case .backslashN: .custom("\\N")
            case .custom: .custom(customNullToken.isEmpty ? "\\N" : customNullToken)
            }
            return .csv(
                mode: csvMode,
                nullSentinel: sentinel,
                includeHeader: includeHeader,
                delimiter: UInt8(ascii: ",")
            )
        case .json:
            return .json(style: jsonStyle, preserveBigNumbersAsString: preserveBigNumbers)
        }
    }

    private var canExport: Bool {
        switch scopeChoice {
        case .selection: selectionRowCount > 0
        case .loadedBuffer: loadedRowCount > 0
        case .fullQuery:
            supportsFullExport && (fullQueryDisplaySql == nil || confirmedSqlReexec)
        }
    }

    private func presentSavePanel(format: AppExportFormat) {
        let panel = NSSavePanel()
        panel.canCreateDirectories = true
        let ext = formatKind == .csv ? "csv" : (jsonStyle == .ndjson ? "ndjson" : "json")
        let sanitized = targetLabel
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: ":", with: "_")
            .replacingOccurrences(of: " ", with: "_")
        panel.nameFieldStringValue = "\(sanitized).\(ext)"
        panel.allowedContentTypes = formatKind == .csv ? [.commaSeparatedText] : [.json]
        guard panel.runModal() == .OK, let url = panel.url else { return }
        onStartExport(scopeChoice, format, url)
    }
}
