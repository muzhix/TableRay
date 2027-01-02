import AppKit
import Foundation

/// Online snapshot capture (independent short-lived `Metadata` sessions), credential resolution,
/// scope expansion, and atomic `PlanOnly` export actions for `SchemaCompareViewModel`.
public extension SchemaCompareViewModel {
    /// Captures both desired and target schema snapshots using independent `Metadata` sessions.
    /// If either endpoint lacks cached Keychain credentials, opens a lightweight in-window credential sheet
    /// rather than spawning an extra main workspace window.
    func captureAndCompare() async {
        guard let desired = desiredProfile, let target = targetProfile else {
            errorMessage = "请先选择期望结构（源端）和准备修改（目标端）连接配置。"
            return
        }
        if desired.engineKind != target.engineKind {
            errorMessage = "不支持跨方言比较（\(desired.engineKind.rawValue) 与 \(target.engineKind.rawValue)）。请选择同方言环境。"
            return
        }
        let dDb = desiredDatabase.trimmingCharacters(in: .whitespacesAndNewlines)
        let tDb = targetDatabase.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !dDb.isEmpty, !tDb.isEmpty else {
            errorMessage = "请填写源端与目标端的数据库名称。"
            return
        }

        guard let desiredSecrets = resolveSecretsOrPrompt(for: desired, sideLabel: "期望结构（源端）"),
              let targetSecrets = resolveSecretsOrPrompt(for: target, sideLabel: "准备修改（目标端）")
        else {
            return
        }

        let desiredTarget = CaptureEndpointParams(
            profile: desired,
            database: dDb,
            secrets: desiredSecrets
        )
        let targetEndpoint = CaptureEndpointParams(
            profile: target,
            database: tDb,
            secrets: targetSecrets
        )
        await performParallelCapture(desired: desiredTarget, target: targetEndpoint)
    }

    private struct CaptureEndpointParams {
        let profile: AppConnectionProfile
        let database: String
        let secrets: (db: String, ssh: String?)
    }

    private func performParallelCapture(
        desired: CaptureEndpointParams,
        target: CaptureEndpointParams
    ) async {
        isCapturing = true
        errorMessage = nil
        statusBanner = nil
        bindingMode = .onlineProfiles
        defer {
            isCapturing = false
            transientDbPasswords.removeAll()
            transientSshPasswords.removeAll()
        }

        let desiredSchemaOpt = normalizeOptionalSchema(desiredSchema, dialect: desired.profile.engineKind)
        let targetSchemaOpt = normalizeOptionalSchema(targetSchema, dialect: target.profile.engineKind)
        let desiredScope = makeScope(schema: desiredSchemaOpt, tableName: focusedTableName)
        let targetScope = makeScope(schema: targetSchemaOpt, tableName: focusedTableName)
        // ADR-0012 / E-08: NEVER persist either side's snapshot when ANY side is Protected / ReadOnlyGuard.
        let allowLocalStore = desired.profile.safetyProfile == .standard
            && target.profile.safetyProfile == .standard

        do {
            async let desiredTask = engine.captureDatabaseSchemaSnapshot(
                connectionId: desired.profile.connectionId,
                database: desired.database,
                schema: desiredSchemaOpt,
                scope: desiredScope,
                passwordOrToken: desired.secrets.db,
                sshPassword: desired.secrets.ssh,
                allowLocalStore: allowLocalStore
            )
            async let targetTask = engine.captureDatabaseSchemaSnapshot(
                connectionId: target.profile.connectionId,
                database: target.database,
                schema: targetSchemaOpt,
                scope: targetScope,
                passwordOrToken: target.secrets.db,
                sshPassword: target.secrets.ssh,
                allowLocalStore: allowLocalStore
            )
            let (dSnap, tSnap) = try await (desiredTask, targetTask)
            desiredSnapshot = dSnap
            targetSnapshot = tSnap
            isConfigStale = false
            staleConfigDetail = nil
            recomputeDiffAndPlan(applyDefaults: true)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    /// Expands a single-table fast compare into a full database/schema batch compare while keeping focus.
    func expandToWholeDatabaseOrSchema() async {
        focusedTableName = nil
        await captureAndCompare()
    }

    func submitCredentialPrompt(dbPassword: String, sshPassword: String?) {
        guard let prompt = credentialPrompt else { return }
        transientDbPasswords[prompt.profile.connectionId] = dbPassword
        if let sshPassword, !sshPassword.isEmpty {
            transientSshPasswords[prompt.profile.connectionId] = sshPassword
        }
        let purpose = pendingCredentialPurpose
        pendingCredentialPurpose = .captureAndCompare
        credentialPrompt = nil
        switch purpose {
        case .captureAndCompare:
            Task { await captureAndCompare() }
        case let .discovery(isTarget):
            Task { await refreshEndpointDiscovery(isTarget: isTarget, forceNetwork: true) }
        }
    }

    /// Copies the rendered migration SQL to the macOS pasteboard.
    func copyMigrationSqlToClipboard() {
        guard let plan else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(plan.renderedSql, forType: .string)
        statusBanner = (message: "已复制迁移 SQL 到剪贴板（共 \(plan.steps.count) 步，仅导出审查，未执行）。", isWarning: false)
    }

    /// Exports only the read-only precheck SQL atomically via Rust `exportMigrationBundle(.prechecksOnly)` (`0600` +
    /// `fsync`).
    func exportPrechecksOnly() {
        exportMigrationBundle(mode: .prechecksOnly)
    }

    /// Exports the `PlanOnly` migration bundle atomically via `NSSavePanel` -> Rust `exportMigrationBundle`.
    func exportMigrationBundle(mode: AppMigrationBundleMode) {
        guard canExportPlan, let plan else { return }
        let panel = NSSavePanel()
        panel.canCreateDirectories = true
        switch mode {
        case .singleSqlFile:
            panel.title = "导出迁移 SQL（PlanOnly）"
            panel.nameFieldStringValue = defaultExportBaseName() + ".sql"
        case .prechecksOnly:
            panel.title = "仅导出只读前置预检查询"
            panel.nameFieldStringValue = defaultExportBaseName() + "-prechecks.sql"
        case .directoryBundle:
            panel.title = "导出完整迁移目录包（migration.sql / prechecks.sql / report.md）"
            panel.nameFieldStringValue = defaultExportBaseName() + "-bundle"
        }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            // Freeze & persist plan via `prepareMigrationPlan` ONLY on explicit export (respects
            // Protected/ReadOnlyGuard).
            let exportPlan = try freezePlanForExport() ?? plan
            let receipt = try engine.exportMigrationBundle(
                planJson: exportPlan.planJson,
                outputPath: url.path,
                bundleMode: mode
            )
            let countDesc = receipt.writtenFiles.count == 1
                ? url.lastPathComponent
                : "\(url.lastPathComponent)（\(receipt.writtenFiles.count) 个文件）"
            let verb = mode == .prechecksOnly ? "已原子导出只读预检查询" : "已原子导出迁移脚本"
            statusBanner = (
                message: "\(verb)：\(countDesc)（\(receipt.totalBytes) 字节）。请经评审后在目标环境执行。",
                isWarning: false
            )
        } catch {
            errorMessage = "导出失败：\(error.localizedDescription)"
        }
    }

    private func defaultExportBaseName() -> String {
        let src = desiredSnapshot?.endpoint.database ?? (desiredDatabase.isEmpty ? "source" : desiredDatabase)
        let dst = targetSnapshot?.endpoint.database ?? (targetDatabase.isEmpty ? "target" : targetDatabase)
        return "migration-\(sanitizeFileName(src))-to-\(sanitizeFileName(dst))"
    }

    private func sanitizeFileName(_ raw: String) -> String {
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-_"))
        return raw.unicodeScalars.map { allowed.contains($0) ? Character($0) : "_" }.map(String.init).joined()
    }

    private func normalizeOptionalSchema(_ raw: String, dialect: AppEngineKind) -> String? {
        guard dialect == .postgres else { return nil }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    private func makeScope(schema: String?, tableName: String?) -> AppSnapshotScopeKind {
        if let table = tableName?.trimmingCharacters(in: .whitespacesAndNewlines), !table.isEmpty {
            return .singleTable(schemaName: schema, tableName: table)
        }
        if let schema, !schema.isEmpty {
            return .singleSchema(schemaName: schema)
        }
        return .wholeDatabase
    }

    private func resolveSecretsOrPrompt(
        for profile: AppConnectionProfile,
        sideLabel: String
    ) -> (db: String, ssh: String?)? {
        let dbSecret: String? = if let typed = transientDbPasswords[profile.connectionId] {
            typed
        } else if let ref = profile.credentialRef, !ref.isEmpty {
            try? keychain.loadSecret(forAccount: ref)
        } else {
            ""
        }

        let requiresSsh = profile.sshPolicy.credentialRef != nil
        var sshSecret: String?
        if let typedSsh = transientSshPasswords[profile.connectionId] {
            sshSecret = typedSsh
        } else if let sshRef = profile.sshPolicy.credentialRef, !sshRef.isEmpty {
            sshSecret = try? keychain.loadSecret(forAccount: sshRef)
        }

        if let dbSecret, !requiresSsh || sshSecret != nil {
            return (dbSecret, sshSecret)
        }
        pendingCredentialPurpose = .captureAndCompare
        credentialPrompt = SchemaCompareCredentialPrompt(
            sideLabel: sideLabel,
            profile: profile,
            requiresSshPassword: requiresSsh && sshSecret == nil,
            reason: "连接「\(profile.name)」尚未在 Keychain 中找到密码，请临时输入以采集只读 Metadata 快照（仅本次握手使用，不打开主工作窗口）。"
        )
        return nil
    }
}
