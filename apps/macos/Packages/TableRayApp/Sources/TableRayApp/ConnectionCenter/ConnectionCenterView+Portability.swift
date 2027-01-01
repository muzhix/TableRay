import AppKit
import Foundation

extension ConnectionCenterView {
    func exportSanitizedProfiles() {
        exportSanitizedProfiles(selectedIds: [])
    }

    func exportSanitizedProfiles(selectedIds: [String]) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "tableray-connections-sanitized.json"
        if panel.runModal() == .OK, let url = panel.url {
            do {
                let json = try engine.exportProfilesSanitized(selectedIds: selectedIds)
                try json.write(to: url, atomically: true, encoding: .utf8)
                setFeedback("已导出无密码连接清单（已剥离全部凭据）", tone: .success)
            } catch {
                setFeedback(error.localizedDescription, tone: .error)
            }
        }
    }

    func importSanitizedProfiles() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        if panel.runModal() == .OK, let url = panel.url {
            do {
                let json = try String(contentsOf: url, encoding: .utf8)
                let imported = try engine.importProfilesSanitized(jsonPayload: json)
                reloadProfiles()
                setFeedback("已导入 \(imported.count) 个连接配置（请按需编辑补录 Keychain 密码）", tone: .success)
            } catch {
                setFeedback(error.localizedDescription, tone: .error)
            }
        }
    }
}
