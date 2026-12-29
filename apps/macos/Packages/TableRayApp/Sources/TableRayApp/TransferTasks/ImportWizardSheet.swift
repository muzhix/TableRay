import AppKit
import SwiftUI

/// Four-stage CSV import wizard with full-file precheck, `NULL` vs `""` preview,
/// fail-fast batched execution, and one-click atomic export of remaining rows (`T06` import, `M4-08`).
public struct ImportWizardSheet: View {
    public let target: AppObjectIdentity
    public let environmentTag: EnvironmentTag
    public let safetyProfile: AppSafetyProfile
    public let targetColumns: [String]
    public let onPrecheck: (AppImportSpec) async -> Result<AppImportPrecheckReport, Error>
    public let onStartImport: (AppImportSpec, String?) async -> Result<AppImportOutcome, Error>
    public let onExportRemaining: (String, String) -> Result<AppRemainingCsvExportOutcome, Error>
    public let onDismiss: () -> Void

    @State private var csvPath = ""
    @State private var hasHeader = true
    @State private var unquotedEmptyIsNull = true
    @State private var nullSentinel = ""
    @State private var conflictStrategy: AppImportConflictStrategy = .insertOnly
    @State private var batchSizeText = "500"
    @State private var mappings: [AppImportColumnMapping] = []

    @State private var isPrechecking = false
    @State private var precheckReport: AppImportPrecheckReport?
    @State private var isImporting = false
    @State private var importOutcome: AppImportOutcome?
    @State private var protectedConfirmText = ""
    @State private var statusMessage: String?

    public init(
        target: AppObjectIdentity,
        environmentTag: EnvironmentTag,
        safetyProfile: AppSafetyProfile,
        targetColumns: [String],
        onPrecheck: @escaping (AppImportSpec) async -> Result<AppImportPrecheckReport, Error>,
        onStartImport: @escaping (AppImportSpec, String?) async -> Result<AppImportOutcome, Error>,
        onExportRemaining: @escaping (String, String) -> Result<AppRemainingCsvExportOutcome, Error>,
        onDismiss: @escaping () -> Void
    ) {
        self.target = target
        self.environmentTag = environmentTag
        self.safetyProfile = safetyProfile
        self.targetColumns = targetColumns
        self.onPrecheck = onPrecheck
        self.onStartImport = onStartImport
        self.onExportRemaining = onExportRemaining
        self.onDismiss = onDismiss
    }

    private var currentSpec: AppImportSpec {
        let sentinel = nullSentinel.trimmingCharacters(in: .whitespacesAndNewlines)
        let batch = UInt32(batchSizeText.trimmingCharacters(in: .whitespacesAndNewlines)) ?? 500
        return AppImportSpec(
            target: target,
            csvPath: csvPath,
            format: AppCsvFormatOptions(
                delimiter: UInt8(ascii: ","),
                hasHeader: hasHeader,
                nullSentinel: sentinel.isEmpty ? nil : sentinel,
                unquotedEmptyIsNull: unquotedEmptyIsNull,
                trimBom: true
            ),
            mappings: mappings,
            conflictStrategy: conflictStrategy,
            batchSize: max(1, min(batch, 2_000))
        )
    }

    private var canStartImport: Bool {
        guard !isImporting, safetyProfile != .readOnlyGuard else { return false }
        guard let report = precheckReport, report.canProceed else { return false }
        if safetyProfile == .protected {
            return protectedConfirmText.trimmingCharacters(in: .whitespacesAndNewlines) == target.database
        }
        return true
    }

    public var body: some View {
        VStack(spacing: 0) {
            headerBar
            Divider()
            ScrollView {
                VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
                    fileAndFormatSection
                    if !mappings.isEmpty {
                        mappingSection
                    }
                    if let report = precheckReport {
                        precheckReportSection(report)
                    }
                    if let outcome = importOutcome {
                        outcomeSection(outcome)
                    }
                    if safetyProfile == .protected, precheckReport?.canProceed == true {
                        protectedConfirmRow
                    }
                    if let statusMessage {
                        Text(statusMessage)
                            .font(.caption)
                            .foregroundStyle(SemanticTokens.secondaryText)
                    }
                }
                .padding(16)
            }
            Divider()
            footerBar
        }
        .frame(width: 800, height: 600)
        .background(SemanticTokens.windowBackground)
    }

    private var headerBar: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Label("CSV 导入", systemImage: "square.and.arrow.down")
                .font(.headline)
            EnvironmentBadge(tag: environmentTag, safetyProfile: safetyProfile, isDemoData: false)
            Text(
                target.schema.map { "\(target.database).\($0).\(target.objectName)" }
                    ?? "\(target.database).\(target.objectName)"
            )
                .font(.caption.monospaced())
                .foregroundStyle(SemanticTokens.secondaryText)
            Spacer()
            Text("参数化分批 · 遇错即停 · 禁服务端读本地文件")
                .font(.caption)
                .foregroundStyle(SemanticTokens.tertiaryText)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }

    private var fileAndFormatSection: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingSM) {
            HStack(spacing: SemanticTokens.spacingSM) {
                TextField("请选择本地 CSV 文件（经系统面板授权）", text: $csvPath)
                    .textFieldStyle(.roundedBorder)
                    .disabled(true)
                Button("选择 CSV…", action: pickCsvFile)
            }

            HStack(spacing: SemanticTokens.spacingMD) {
                Toggle("首行为表头", isOn: $hasHeader)
                    .toggleStyle(.checkbox)
                Toggle("未加引号空字段视为 NULL（\"\" 视为空串）", isOn: $unquotedEmptyIsNull)
                    .toggleStyle(.checkbox)
                HStack(spacing: 4) {
                    Text("NULL 哨兵").font(.caption).foregroundStyle(SemanticTokens.secondaryText)
                    TextField("如 \\N", text: $nullSentinel)
                        .textFieldStyle(.roundedBorder)
                        .frame(width: 72)
                }
            }

            HStack(spacing: SemanticTokens.spacingMD) {
                Picker("冲突策略", selection: $conflictStrategy) {
                    ForEach(AppImportConflictStrategy.allCases) { s in
                        Text(s.rawValue).tag(s)
                    }
                }
                .pickerStyle(.menu)
                .frame(maxWidth: 380)

                HStack(spacing: 4) {
                    Text("每批行数").font(.caption).foregroundStyle(SemanticTokens.secondaryText)
                    TextField("500", text: $batchSizeText)
                        .textFieldStyle(.roundedBorder)
                        .frame(width: 68)
                }
                Spacer()
                Button {
                    runPrecheck()
                } label: {
                    if isPrechecking {
                        ProgressView().controlSize(.small)
                    } else {
                        Label("全文件预检", systemImage: "checkmark.shield")
                    }
                }
                .disabled(csvPath.isEmpty || isPrechecking)
            }
        }
        .padding(12)
        .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 8))
    }

    private var mappingSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("列映射（共 \(mappings.count) 列）").font(.subheadline.weight(.medium))
            VStack(spacing: 4) {
                ForEach($mappings) { $m in
                    HStack {
                        Text("#\(m.csvColumnIndex + 1) \(m.csvHeaderName)")
                            .font(.caption.monospaced())
                            .frame(width: 220, alignment: .leading)
                        Image(systemName: "arrow.right")
                            .font(.caption2)
                            .foregroundStyle(SemanticTokens.tertiaryText)
                        Picker("目标列", selection: $m.targetColumnName) {
                            ForEach(targetColumns, id: \.self) { col in
                                Text(col).tag(col)
                            }
                        }
                        .labelsHidden()
                        .frame(width: 220)
                        Spacer()
                    }
                }
            }
            .padding(10)
            .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 8))
        }
    }

    private func precheckReportSection(_ report: AppImportPrecheckReport) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: report.canProceed ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                    .foregroundStyle(report.canProceed ? SemanticTokens.successAccent : SemanticTokens.dangerAccent)
                Text(
                    "总数据行 \(report.totalDataRows) · 通过 \(report.validRows) · 问题 \(report.issueCount)"
                )
                .font(.subheadline.weight(.medium))
            }

            if !report.sampleIssues.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(report.sampleIssues.prefix(12)) { issue in
                        Text("行 \(issue.csvLineNumber) [\(issue.kind.rawValue)]: \(issue.message)")
                            .font(.caption.monospaced())
                            .foregroundStyle(SemanticTokens.dangerAccent)
                    }
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(SemanticTokens.dangerAccent.opacity(0.08), in: RoundedRectangle(cornerRadius: 6))
            }

            if !report.previewRows.isEmpty {
                Text("前 \(report.previewRows.count) 行解析预览（显式区分 NULL 与 \"\"）")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
                ScrollView(.horizontal) {
                    VStack(alignment: .leading, spacing: 3) {
                        ForEach(Array(report.previewRows.prefix(6).enumerated()), id: \.offset) { idx, row in
                            HStack(spacing: 8) {
                                Text("#\(idx + 1)")
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(SemanticTokens.tertiaryText)
                                    .frame(width: 28, alignment: .trailing)
                                ForEach(Array(row.enumerated()), id: \.offset) { _, val in
                                    Text(formatPreviewValue(val))
                                        .font(.caption.monospaced())
                                        .foregroundStyle(
                                            val == .null ? SemanticTokens.tertiaryText : SemanticTokens.primaryText
                                        )
                                        .padding(.horizontal, 6)
                                        .padding(.vertical, 2)
                                        .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 4))
                                }
                            }
                        }
                    }
                }
            }
        }
        .padding(10)
        .background(SemanticTokens.subtleSurface.opacity(0.5), in: RoundedRectangle(cornerRadius: 8))
    }

    private func outcomeSection(_ outcome: AppImportOutcome) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            switch outcome {
            case let .succeeded(_, _, batches, rows):
                Label("导入完成：共提交 \(batches) 批 / \(rows) 行。", systemImage: "checkmark.circle.fill")
                    .foregroundStyle(SemanticTokens.successAccent)
            case let .failedPartial(
                task, _, batches, rows, failedBatch, startLine, endLine, remaining, _, errMsg
            ):
                Label(
                    "第 \(failedBatch) 批（CSV 行 \(startLine)–\(endLine)）失败已回滚并停续导入。",
                    systemImage: "xmark.octagon.fill"
                )
                .foregroundStyle(SemanticTokens.dangerAccent)
                Text("已提交生效：\(batches) 批（\(rows) 行）· 失败与未读剩余：\(remaining) 行 · 原因：\(errMsg)")
                    .font(.caption)
                Button("导出失败批与未导入剩余行 CSV…") {
                    exportRemaining(taskId: task.taskId)
                }
            case let .cancelled(task, _, batches, rows, remaining, _):
                Label(
                    "已取消：已提交 \(batches) 批（\(rows) 行），剩余 \(remaining) 行未导入。",
                    systemImage: "stop.circle.fill"
                )
                .foregroundStyle(SemanticTokens.warningAccent)
                Button("导出未导入剩余行 CSV…") {
                    exportRemaining(taskId: task.taskId)
                }
            case let .pendingVerification(_, verif, batches, rows, uncertainBatch):
                Label(
                    "第 \(uncertainBatch) 批提交前断线，已生成对象级待核实项（\(verif.verificationId)）。",
                    systemImage: "exclamationmark.shield.fill"
                )
                .foregroundStyle(SemanticTokens.dangerAccent)
                Text("此前已确认提交 \(batches) 批（\(rows) 行）。请先完成核验，绝不自动重试。")
                    .font(.caption)
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SemanticTokens.subtleSurface, in: RoundedRectangle(cornerRadius: 8))
    }

    private var protectedConfirmRow: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Image(systemName: "shield.lefthalf.filled")
                .foregroundStyle(SemanticTokens.warningAccent)
            Text("Protected 环境二次核对：请输入目标库名「\(target.database)」")
                .font(.caption)
            TextField(target.database, text: $protectedConfirmText)
                .textFieldStyle(.roundedBorder)
                .frame(width: 180)
        }
        .padding(10)
        .background(SemanticTokens.warningAccent.opacity(0.1), in: RoundedRectangle(cornerRadius: 6))
    }

    private var footerBar: some View {
        HStack {
            Spacer()
            Button("关闭", action: onDismiss)
                .keyboardShortcut(.cancelAction)
            Button {
                runImport()
            } label: {
                if isImporting {
                    ProgressView().controlSize(.small)
                } else {
                    Text("导入到「\(environmentTag.name)」")
                }
            }
            .buttonStyle(.borderedProminent)
            .disabled(!canStartImport)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
    }

    private func pickCsvFile() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url {
            csvPath = url.path
            precheckReport = nil
            importOutcome = nil
            autoBuildInitialMappings(from: url)
        }
    }

    private func autoBuildInitialMappings(from url: URL) {
        guard let handle = try? FileHandle(forReadingFrom: url),
              let data = try? handle.read(upToCount: 8192),
              let text = String(data: data, encoding: .utf8)
        else { return }
        let firstLine = text
            .replacingOccurrences(of: "\u{FEFF}", with: "")
            .split(whereSeparator: \.isNewline)
            .first
            .map(String.init) ?? ""
        let headers = firstLine.split(separator: ",", omittingEmptySubsequences: false).map {
            $0.trimmingCharacters(in: CharacterSet(charactersIn: " \""))
        }
        let targetLookup = Dictionary(
            uniqueKeysWithValues: targetColumns.map { ($0.lowercased(), $0) }
        )
        mappings = headers.enumerated().compactMap { idx, rawHeader in
            let header = hasHeader ? rawHeader : "col_\(idx + 1)"
            let matched = targetLookup[header.lowercased()]
                ?? (idx < targetColumns.count ? targetColumns[idx] : nil)
            guard let targetCol = matched else { return nil }
            return AppImportColumnMapping(
                csvColumnIndex: UInt32(idx),
                csvHeaderName: header,
                targetColumnName: targetCol
            )
        }
    }

    private func runPrecheck() {
        isPrechecking = true
        statusMessage = nil
        let spec = currentSpec
        Task {
            let res = await onPrecheck(spec)
            isPrechecking = false
            switch res {
            case let .success(report):
                precheckReport = report
            case let .failure(err):
                statusMessage = "预检失败：\(err.localizedDescription)"
            }
        }
    }

    private func runImport() {
        isImporting = true
        statusMessage = nil
        let spec = currentSpec
        let confirm = safetyProfile == .protected ? protectedConfirmText : nil
        Task {
            let res = await onStartImport(spec, confirm)
            isImporting = false
            switch res {
            case let .success(out):
                importOutcome = out
            case let .failure(err):
                statusMessage = "导入失败：\(err.localizedDescription)"
            }
        }
    }

    private func exportRemaining(taskId: String) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "\(target.objectName)_remaining.csv"
        if panel.runModal() == .OK, let url = panel.url {
            switch onExportRemaining(taskId, url.path) {
            case let .success(out):
                statusMessage = "已原子导出 \(out.exportedDataRows) 行至 \(out.outputPath)"
            case let .failure(err):
                statusMessage = "导出剩余行失败：\(err.localizedDescription)"
            }
        }
    }

    private func formatPreviewValue(_ val: AppTypedValue) -> String {
        switch val {
        case .null: "NULL"
        case .emptyString: "\"\""
        case .dbDefault: "DEFAULT"
        case let .int64(v): String(v)
        case let .uint64(v): String(v)
        case let .decimal(raw, _): raw
        case let .text(s): s
        case let .temporal(raw, _, _): raw
        case let .blob(_, totalLen): "<BLOB \(totalLen)B>"
        case let .unloaded(byteLen, preview): preview ?? "<\(byteLen)B>"
        case let .unknown(_, dialectType): "<\(dialectType)>"
        }
    }
}
