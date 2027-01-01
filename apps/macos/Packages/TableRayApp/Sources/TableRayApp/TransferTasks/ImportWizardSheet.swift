import AppKit
import SwiftUI

/// Explicit wizard step for the 4-stage CSV import workflow (`plan-m4.md §3.6.2`).
public enum ImportWizardStep: Int, CaseIterable, Identifiable, Sendable {
    case selectFileAndFormat = 1
    case mapColumnsAndStrategy = 2
    case precheckReview = 3
    case executeAndReceipt = 4

    public var id: Int { rawValue }

    public var title: String {
        switch self {
        case .selectFileAndFormat: "1. 文件与格式"
        case .mapColumnsAndStrategy: "2. 列映射与策略"
        case .precheckReview: "3. 全文件预检"
        case .executeAndReceipt: "4. 执行与结果"
        }
    }
}

/// Supported CSV field delimiters in `ImportWizardSheet`.
enum CsvDelimiterOption: UInt8, CaseIterable, Identifiable {
    case comma = 44 // ,
    case tab = 9 // \t
    case semicolon = 59 // ;

    var id: UInt8 { rawValue }

    var label: String {
        switch self {
        case .comma: "逗号 (,)"
        case .tab: "制表符 (Tab)"
        case .semicolon: "分号 (;)"
        }
    }

    var character: Character {
        Character(UnicodeScalar(rawValue))
    }
}

/// Interactive column mapping row allowing users to toggle (include/skip) individual CSV columns.
struct ImportEditableColumnMapping: Identifiable, Equatable {
    let csvColumnIndex: UInt32
    let csvHeaderName: String
    var targetColumnName: String
    var isIncluded: Bool

    var id: UInt32 { csvColumnIndex }
}

/// Four-stage CSV import wizard with full-file precheck, aligned `NULL` vs `""` tabular preview,
/// fail-fast batched execution, and one-click atomic export of remaining rows (`T06` import, `M4-08`).
public struct ImportWizardSheet: View {
    public let target: AppObjectIdentity
    public let environmentTag: EnvironmentTag
    public let safetyProfile: AppSafetyProfile
    public let targetColumns: [String]
    public let onPrecheck: (AppImportSpec) async -> Result<AppImportPrecheckReport, Error>
    public let onStartImport: (AppImportSpec, String?) async -> Result<AppImportOutcome, Error>
    public let onExportRemaining: (String, String) -> Result<AppRemainingCsvExportOutcome, Error>
    public let onCancelActiveImport: (() -> Void)?
    public let onDismiss: () -> Void

    @State var currentStep: ImportWizardStep = .selectFileAndFormat
    @State var csvUrl: URL?
    @State var csvPath = ""
    @State var delimiter: CsvDelimiterOption = .comma
    @State var hasHeader = true
    @State var unquotedEmptyIsNull = true
    @State var nullSentinel = ""
    @State var conflictStrategy: AppImportConflictStrategy = .insertOnly
    @State var batchSizeText = "500"
    @State var editableMappings: [ImportEditableColumnMapping] = []

    @State var isPrechecking = false
    @State var precheckReport: AppImportPrecheckReport?
    @State var isImporting = false
    @State var importOutcome: AppImportOutcome?
    @State var protectedConfirmText = ""
    @State var statusMessage: String?
    @State var statusIsError = false

    public init(
        target: AppObjectIdentity,
        environmentTag: EnvironmentTag,
        safetyProfile: AppSafetyProfile,
        targetColumns: [String],
        onPrecheck: @escaping (AppImportSpec) async -> Result<AppImportPrecheckReport, Error>,
        onStartImport: @escaping (AppImportSpec, String?) async -> Result<AppImportOutcome, Error>,
        onExportRemaining: @escaping (String, String) -> Result<AppRemainingCsvExportOutcome, Error>,
        onCancelActiveImport: (() -> Void)? = nil,
        onDismiss: @escaping () -> Void
    ) {
        self.target = target
        self.environmentTag = environmentTag
        self.safetyProfile = safetyProfile
        self.targetColumns = targetColumns
        self.onPrecheck = onPrecheck
        self.onStartImport = onStartImport
        self.onExportRemaining = onExportRemaining
        self.onCancelActiveImport = onCancelActiveImport
        self.onDismiss = onDismiss
    }

    var activeMappings: [AppImportColumnMapping] {
        editableMappings
            .filter(\.isIncluded)
            .map {
                AppImportColumnMapping(
                    csvColumnIndex: $0.csvColumnIndex,
                    csvHeaderName: $0.csvHeaderName,
                    targetColumnName: $0.targetColumnName
                )
            }
    }

    var currentSpec: AppImportSpec {
        let sentinel = nullSentinel.trimmingCharacters(in: .whitespacesAndNewlines)
        let batch = UInt32(batchSizeText.trimmingCharacters(in: .whitespacesAndNewlines)) ?? 500
        return AppImportSpec(
            target: target,
            csvPath: csvPath,
            format: AppCsvFormatOptions(
                delimiter: delimiter.rawValue,
                hasHeader: hasHeader,
                nullSentinel: sentinel.isEmpty ? nil : sentinel,
                unquotedEmptyIsNull: unquotedEmptyIsNull,
                trimBom: true
            ),
            mappings: activeMappings,
            conflictStrategy: conflictStrategy,
            batchSize: max(1, min(batch, 2000))
        )
    }

    var canAdvanceFromStep1: Bool {
        !csvPath.isEmpty && !editableMappings.isEmpty
    }

    var canRunPrecheck: Bool {
        !csvPath.isEmpty && !activeMappings.isEmpty && !isPrechecking
    }

    var canStartImport: Bool {
        guard !isImporting, safetyProfile != .readOnlyGuard,
              let report = precheckReport, report.canProceed
        else { return false }
        if safetyProfile == .protected {
            return protectedConfirmText.trimmingCharacters(in: .whitespacesAndNewlines) == target.database
        }
        return true
    }

    public var body: some View {
        AppModalSheetScaffold(
            title: "CSV 流式导入向导",
            subtitle: targetQualifiedPath,
            systemImage: "square.and.arrow.down",
            headerTrailing: {
                EnvironmentBadge(
                    tag: environmentTag,
                    safetyProfile: safetyProfile,
                    isDemoData: false
                )
            },
            content: {
                stepIndicatorBar
                if safetyProfile == .readOnlyGuard {
                    AppInlineCallout(
                        "当前连接启用了「只读护栏」，仅可进行本地 CSV 预检，已阻断一切写入提交。",
                        systemImage: "lock.fill",
                        color: SemanticTokens.warningAccent
                    )
                }
                stepBodyContent
            },
            footerLeading: {
                footerStatusView
            },
            footerTrailing: {
                footerActionButtons
            }
        )
        .frame(width: 780, height: preferredHeight)
        .onChange(of: hasHeader) { _, _ in
            if let csvUrl {
                rebuildInitialMappings(from: csvUrl)
            }
        }
        .onChange(of: delimiter) { _, _ in
            if let csvUrl {
                rebuildInitialMappings(from: csvUrl)
            }
        }
    }

    private var preferredHeight: CGFloat {
        switch currentStep {
        case .selectFileAndFormat: 430
        case .mapColumnsAndStrategy: 530
        case .precheckReview: 580
        case .executeAndReceipt: 430
        }
    }

    private var targetQualifiedPath: String {
        target.schema.map { "\(target.database).\($0).\(target.objectName)" }
            ?? "\(target.database).\(target.objectName)"
    }
}

extension ImportWizardSheet {
    func pickCsvFile() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url {
            csvUrl = url
            csvPath = url.path
            precheckReport = nil
            importOutcome = nil
            statusMessage = nil
            statusIsError = false
            rebuildInitialMappings(from: url)
        }
    }

    func rebuildInitialMappings(from url: URL) {
        guard let handle = try? FileHandle(forReadingFrom: url),
              let data = try? handle.read(upToCount: 16384),
              let text = String(data: data, encoding: .utf8)
        else { return }
        let cleaned = text.replacingOccurrences(of: "\u{FEFF}", with: "")
        let firstLine = cleaned.split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
        let parsedCells = Self.parseCsvLineRespectingQuotes(firstLine, delimiter: delimiter.character)
        let targetLookup = Dictionary(
            uniqueKeysWithValues: targetColumns.map { ($0.lowercased(), $0) }
        )
        editableMappings = parsedCells.enumerated().map { idx, rawHeader in
            let trimmed = rawHeader.trimmingCharacters(in: .whitespacesAndNewlines)
            let header = hasHeader ? (trimmed.isEmpty ? "col_\(idx + 1)" : trimmed) : "col_\(idx + 1)"
            let exactMatch = targetLookup[header.lowercased()]
            let positionalFallback = idx < targetColumns.count ? targetColumns[idx] : targetColumns.first
            let targetCol = exactMatch ?? positionalFallback ?? ""
            return ImportEditableColumnMapping(
                csvColumnIndex: UInt32(idx),
                csvHeaderName: header,
                targetColumnName: targetCol,
                isIncluded: exactMatch != nil || idx < targetColumns.count
            )
        }
        precheckReport = nil
    }

    func runPrecheckAndAdvance() {
        currentStep = .precheckReview
        isPrechecking = true
        statusMessage = nil
        statusIsError = false
        let spec = currentSpec
        Task {
            let res = await onPrecheck(spec)
            isPrechecking = false
            switch res {
            case let .success(report):
                precheckReport = report
            case let .failure(err):
                statusIsError = true
                statusMessage = "预检失败：\(err.localizedDescription)"
            }
        }
    }

    func runImportAndAdvance() {
        currentStep = .executeAndReceipt
        isImporting = true
        importOutcome = nil
        statusMessage = nil
        statusIsError = false
        let spec = currentSpec
        let confirm = safetyProfile == .protected ? protectedConfirmText : nil
        Task {
            let res = await onStartImport(spec, confirm)
            isImporting = false
            switch res {
            case let .success(out):
                importOutcome = out
            case let .failure(err):
                statusIsError = true
                statusMessage = "导入失败：\(err.localizedDescription)"
            }
        }
    }

    func exportRemaining(taskId: String) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "\(target.objectName)_remaining.csv"
        if panel.runModal() == .OK, let url = panel.url {
            switch onExportRemaining(taskId, url.path) {
            case let .success(out):
                statusIsError = false
                statusMessage = "已原子导出 \(out.exportedDataRows) 行至 \(url.lastPathComponent)"
            case let .failure(err):
                statusIsError = true
                statusMessage = "导出剩余行失败：\(err.localizedDescription)"
            }
        }
    }

    /// Minimal RFC 4180 single-line parser so quoted headers containing delimiters stay intact.
    /// Pure string parsing; kept `nonisolated` so unit tests and background precheck can call it
    /// without hopping to the MainActor that SwiftUI isolates `View` types onto.
    nonisolated static func parseCsvLineRespectingQuotes(_ line: String, delimiter: Character) -> [String] {
        var cells: [String] = []
        var current = ""
        var inQuotes = false
        let chars = Array(line)
        var idx = 0
        while idx < chars.count {
            let char = chars[idx]
            if inQuotes {
                if char == "\"" {
                    if idx + 1 < chars.count, chars[idx + 1] == "\"" {
                        current.append("\"")
                        idx += 2
                        continue
                    }
                    inQuotes = false
                } else {
                    current.append(char)
                }
            } else if char == "\"", current.isEmpty {
                inQuotes = true
            } else if char == delimiter {
                cells.append(current)
                current = ""
            } else {
                current.append(char)
            }
            idx += 1
        }
        cells.append(current)
        return cells
    }
}
