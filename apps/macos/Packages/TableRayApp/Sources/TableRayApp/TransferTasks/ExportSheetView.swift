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
/// Built on `AppModalSheetScaffold` + `AppFormGroupCard` + `AppFormRow` so labels align strictly
/// on a single right-aligned column, preview boxes remain crisp in Light & Dark modes, and no
/// vertical dead whitespace appears.
public struct ExportSheetView: View {
    public let engine: EngineClient
    public let targetLabel: String
    public let environmentTag: EnvironmentTag?
    public let safetyProfile: AppSafetyProfile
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
        environmentTag: EnvironmentTag? = nil,
        safetyProfile: AppSafetyProfile = .standard,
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
        self.environmentTag = environmentTag
        self.safetyProfile = safetyProfile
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

        AppModalSheetScaffold(
            title: "导出数据（流式原子落盘）",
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
                scopeSection
                formatSection
                previewSection(sample: sample)
            },
            footerLeading: {
                HStack(spacing: 5) {
                    Image(systemName: "lock.doc")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.secondaryText)
                    Text("同目录 0600 临时文件原子更名，取消或磁盘满零损毁")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .lineLimit(1)
                }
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
        .frame(width: 620, height: preferredSheetHeight)
    }
}

private extension ExportSheetView {
    var preferredSheetHeight: CGFloat {
        if scopeChoice == .fullQuery, fullQueryDisplaySql != nil {
            return 665
        }
        return 575
    }

    var scopeSection: some View {
        AppFormGroupCard(title: "导出范围", subtitle: "三选一互斥") {
            VStack(alignment: .leading, spacing: 8) {
                scopeOptionRow(
                    choice: .selection,
                    title: "当前选中 \(selectionRowCount) 行",
                    detail: selectionRowCount == 0 ? "未选中行" : nil,
                    disabled: selectionRowCount == 0
                )
                scopeOptionRow(
                    choice: .loadedBuffer,
                    title: isLoadedTruncated
                        ? "当前已读 \(loadedRowCount) 行（结果已截断，非全量）"
                        : "当前已读结果 \(loadedRowCount) 行",
                    detail: loadedRowCount == 0 ? "无已读结果" : nil,
                    disabled: loadedRowCount == 0
                )
                if supportsFullExport {
                    scopeOptionRow(
                        choice: .fullQuery,
                        title: "发起全量流式读取导出（无分页上限）",
                        detail: fullQueryDisplaySql == nil ? "只读游标流式拉取" : "需核对 SQL",
                        disabled: false
                    )
                }
            }

            if scopeChoice == .fullQuery, let sql = fullQueryDisplaySql {
                Divider().opacity(0.6)
                VStack(alignment: .leading, spacing: 6) {
                    Text("全量导出将重新向目标库执行以下只读 SQL，请核对后显式确认：")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(SemanticTokens.warningAccent)
                    AppCodePreviewBox(text: sql, minHeight: 54, maxHeight: 74)
                    Toggle("我已核对目标环境与上述 SQL，确认发起全量只读流式导出", isOn: $confirmedSqlReexec)
                        .toggleStyle(.checkbox)
                        .font(.system(size: 11.5))
                }
            }
        }
    }

    func scopeOptionRow(
        choice: ExportScopeChoice,
        title: String,
        detail: String?,
        disabled: Bool
    ) -> some View {
        let isSelected = scopeChoice == choice
        return Button {
            guard !disabled else { return }
            scopeChoice = choice
        } label: {
            HStack(spacing: 8) {
                Image(systemName: isSelected ? "largecircle.fill.circle" : "circle")
                    .font(.system(size: 13))
                    .foregroundStyle(
                        disabled
                            ? SemanticTokens.tertiaryText
                            : (isSelected ? Color.accentColor : SemanticTokens.secondaryText)
                    )
                Text(title)
                    .font(.system(size: 12.5))
                    .foregroundStyle(disabled ? SemanticTokens.tertiaryText : SemanticTokens.primaryText)
                Spacer(minLength: 4)
                if let detail {
                    Text(detail)
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(disabled)
    }

    var formatSection: some View {
        AppFormGroupCard(title: "格式与编码") {
            AppFormRow("导出格式", labelWidth: 76) {
                Picker("导出格式", selection: $formatKind) {
                    ForEach(FormatKind.allCases) { kind in
                        Text(kind.rawValue).tag(kind)
                    }
                }
                .labelsHidden()
                .pickerStyle(.segmented)
                .frame(width: 156, alignment: .leading)
                Spacer(minLength: 0)
            }

            if formatKind == .csv {
                AppFormRow("CSV 模式", labelWidth: 76) {
                    Picker("CSV 模式", selection: $csvMode) {
                        Text("RFC 4180 原始无损交换（默认）").tag(AppCsvExportMode.rfc4180Lossless)
                        Text("电子表格安全转义（防公式注入）").tag(AppCsvExportMode.spreadsheetSafe)
                    }
                    .labelsHidden()
                    .pickerStyle(.menu)
                    .frame(maxWidth: .infinity, alignment: .leading)

                    Toggle("包含表头", isOn: $includeHeader)
                        .toggleStyle(.checkbox)
                        .font(.system(size: 12))
                        .fixedSize()
                }

                AppFormRow("NULL 哨兵", labelWidth: 76) {
                    Picker("NULL 哨兵", selection: $nullSentinelKind) {
                        ForEach(NullSentinelChoice.allCases) { item in
                            Text(item.rawValue).tag(item)
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.menu)
                    .frame(width: 172, alignment: .leading)

                    if nullSentinelKind == .custom {
                        TextField("例如 \\N 或 NULL", text: $customNullToken)
                            .textFieldStyle(.roundedBorder)
                            .font(.system(size: 12, design: .monospaced))
                            .frame(width: 124)
                    }
                    Spacer(minLength: 0)
                }
            } else {
                AppFormRow("JSON 布局", labelWidth: 76) {
                    Picker("JSON 布局", selection: $jsonStyle) {
                        Text("标准 JSON 数组 ([...])").tag(AppJsonExportStyle.jsonArray)
                        Text("NDJSON（每行一条 JSON）").tag(AppJsonExportStyle.ndjson)
                    }
                    .labelsHidden()
                    .pickerStyle(.menu)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }

                AppFormRow("精度保真", labelWidth: 76) {
                    Toggle("大整数与高精度小数转为字符串保真", isOn: $preserveBigNumbers)
                        .toggleStyle(.checkbox)
                        .font(.system(size: 12))
                    Spacer(minLength: 0)
                }
            }
        }
    }

    func previewSection(sample: AppExportPreviewSample) -> some View {
        AppFormGroupCard(
            title: "编码语义实时预览",
            subtitle: "含 NULL、空串 \"\"、公式文本、负小数与 UInt64 最大值"
        ) {
            AppCodePreviewBox(text: sample.previewText, minHeight: 82, maxHeight: 112)

            let isLosslessInfoNotice = formatKind == .csv && csvMode == .rfc4180Lossless
            ForEach(sample.warnings, id: \.self) { warning in
                AppInlineCallout(
                    warning,
                    systemImage: isLosslessInfoNotice ? "info.circle.fill" : "exclamationmark.triangle.fill",
                    color: isLosslessInfoNotice ? SemanticTokens.interactiveAccent : SemanticTokens.warningAccent
                )
            }
        }
    }

    var currentExportFormat: AppExportFormat {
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

    var canExport: Bool {
        switch scopeChoice {
        case .selection: selectionRowCount > 0
        case .loadedBuffer: loadedRowCount > 0
        case .fullQuery:
            supportsFullExport && (fullQueryDisplaySql == nil || confirmedSqlReexec)
        }
    }

    func presentSavePanel(format: AppExportFormat) {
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
