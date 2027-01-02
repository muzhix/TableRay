import SwiftUI

/// Lightweight L3 popover allowing users to paste a standard database connection URI
/// (`mysql://`, `postgres://`, `sqlite://`, `clickhouse://`, etc.) to auto-select the engine
/// and pre-fill Step 2 without persisting secrets to disk (`ADR-0015`).
struct ConnectionUriImportPopover: View {
    let onParseUri: (String) -> Result<AppParsedConnectionUri, AppEngineError>
    let onApplyParsed: (AppParsedConnectionUri) -> Void
    let onDismiss: () -> Void

    @State private var uriInput = ""
    @State private var errorMessage: String?
    @FocusState private var isUriFieldFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: SemanticTokens.spacingMD) {
            VStack(alignment: .leading, spacing: 3) {
                Text("从连接 URI 导入")
                    .font(.headline)
                    .foregroundStyle(SemanticTokens.primaryText)
                Text("粘贴标准数据库连接 URI 自动识别数据库引擎并预填表单，密码仅驻留内存与 Keychain。")
                    .font(.caption)
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }

            TextField("例如：postgres://user:pass@127.0.0.1:5432/sales?sslmode=verify-full", text: $uriInput)
                .textFieldStyle(.roundedBorder)
                .font(.system(size: 12, design: .monospaced))
                .focused($isUriFieldFocused)
                .onSubmit(submitParse)

            Text(
                "支持：mysql:// · mariadb:// · postgres:// · cockroachdb:// · redshift:// · "
                    + "sqlite:// · duckdb:// · libsql:// · clickhouse:// · mssql://"
            )
            .font(.caption2)
            .foregroundStyle(SemanticTokens.tertiaryText)
            .fixedSize(horizontal: false, vertical: true)

            if let errorMessage {
                HStack(alignment: .top, spacing: 6) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.dangerAccent)
                        .padding(.top, 1)
                    Text(errorMessage)
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.dangerAccent)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(SemanticTokens.bannerDangerSurface, in: RoundedRectangle(cornerRadius: 6))
                .overlay(
                    RoundedRectangle(cornerRadius: 6)
                        .strokeBorder(SemanticTokens.bannerDangerBorder, lineWidth: 0.75)
                )
            }

            HStack {
                Spacer()
                Button("取消", action: onDismiss)
                    .keyboardShortcut(.cancelAction)
                Button("解析并配置", action: submitParse)
                    .buttonStyle(.borderedProminent)
                    .disabled(uriInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(16)
        .frame(width: 460)
        .onAppear {
            isUriFieldFocused = true
        }
    }

    private func submitParse() {
        errorMessage = nil
        switch onParseUri(uriInput) {
        case let .success(parsed):
            let entry = parsed.engineKind.catalogEntry
            guard entry.isCompiledEnabled else {
                errorMessage = entry.unavailableHint
                    ?? "当前构建尚未启用 \(entry.displayName) 驱动特性。"
                return
            }
            onApplyParsed(parsed)
        case let .failure(err):
            errorMessage = err.uiDetail
        }
    }
}
