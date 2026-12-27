import SwiftUI

/// Dedicated local-file save button bound to `⌘S` for local `.sql` files only.
public struct SqlLocalSaveButton: View {
    public let action: () -> Void

    public init(action: @escaping () -> Void) {
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            Label("保存本地 SQL", systemImage: "square.and.arrow.down")
        }
        .controlSize(.small)
        .keyboardShortcut("s", modifiers: .command)
        .help("⌘S 仅保存本地 .sql 文件。")
    }
}
