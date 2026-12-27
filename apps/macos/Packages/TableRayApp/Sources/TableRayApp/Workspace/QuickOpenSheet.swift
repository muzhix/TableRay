import AppKit
import SwiftUI

/// IME-safe search field that suppresses Return activation while `hasMarkedText()` is true (DESIGN.md §6.2).
struct IMESafeSearchField: NSViewRepresentable {
    @Binding var text: String
    let placeholder: String
    let onCommit: () -> Void
    let onMoveUp: () -> Void
    let onMoveDown: () -> Void
    let onEscape: () -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    func makeNSView(context: Context) -> NSTextField {
        let field = NSTextField(string: text)
        field.placeholderString = placeholder
        field.isBordered = false
        field.focusRingType = .none
        field.drawsBackground = false
        field.font = .systemFont(ofSize: 15)
        field.delegate = context.coordinator
        DispatchQueue.main.async {
            field.window?.makeFirstResponder(field)
        }
        return field
    }

    func updateNSView(_ nsView: NSTextField, context: Context) {
        context.coordinator.parent = self
        if nsView.stringValue != text {
            nsView.stringValue = text
        }
    }

    @MainActor
    final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: IMESafeSearchField

        init(parent: IMESafeSearchField) {
            self.parent = parent
        }

        func controlTextDidChange(_ obj: Notification) {
            guard let field = obj.object as? NSTextField else { return }
            parent.text = field.stringValue
        }

        func control(_: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
            // Never trigger open/escape while Chinese/Japanese IME composition is active.
            if textView.hasMarkedText() {
                return false
            }
            if commandSelector == #selector(NSResponder.insertNewline(_:)) {
                parent.onCommit()
                return true
            }
            if commandSelector == #selector(NSResponder.moveUp(_:)) {
                parent.onMoveUp()
                return true
            }
            if commandSelector == #selector(NSResponder.moveDown(_:)) {
                parent.onMoveDown()
                return true
            }
            if commandSelector == #selector(NSResponder.cancelOperation(_:)) {
                parent.onEscape()
                return true
            }
            return false
        }
    }
}

/// Global Quick Open (`⌘K`) panel with local-first ranking and multi-environment disambiguation.
public struct QuickOpenSheet: View {
    @Bindable public var store: WorkspaceStore

    public init(store: WorkspaceStore) {
        self.store = store
    }

    public var body: some View {
        let ranked = store.rankedQuickOpenEntries
        VStack(spacing: 0) {
            HStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "magnifyingglass")
                    .foregroundStyle(SemanticTokens.secondaryText)
                IMESafeSearchField(
                    text: $store.quickOpenQuery,
                    placeholder: "搜索对象（同名表附环境 · 库 · Schema 标识）…",
                    onCommit: { openSelected(in: ranked) },
                    onMoveUp: { moveSelection(delta: -1, in: ranked) },
                    onMoveDown: { moveSelection(delta: 1, in: ranked) },
                    onEscape: { store.dismissTopLayer() }
                )
            }
            .padding(SemanticTokens.spacingMD)

            Divider()

            List(ranked, selection: $store.quickOpenSelectedId) { entry in
                HStack(spacing: SemanticTokens.spacingSM) {
                    EnvironmentBadge(
                        tag: entry.environmentTag,
                        safetyProfile: entry.safetyProfile,
                        isDemoData: entry.isDemoData
                    )
                    VStack(alignment: .leading, spacing: 2) {
                        Text(entry.identity.objectName)
                            .font(.body.weight(.medium))
                        Text(entry.disambiguatedTitle)
                            .font(.caption)
                            .foregroundStyle(SemanticTokens.secondaryText)
                    }
                    Spacer()
                    Text(entry.dialect.rawValue)
                        .font(.caption2.monospaced())
                        .foregroundStyle(SemanticTokens.tertiaryText)
                }
                .contentShape(Rectangle())
                .onTapGesture {
                    Task { await store.openObject(entry) }
                }
            }
            .frame(minHeight: 240, maxHeight: 340)
        }
        .frame(width: 560)
        .onChange(of: store.quickOpenQuery) { _, _ in
            store.quickOpenSelectedId = QuickOpenRanker.preservedSelectionId(
                previousSelectedId: store.quickOpenSelectedId,
                updatedRankedEntries: store.rankedQuickOpenEntries
            )
        }
    }

    private func moveSelection(delta: Int, in ranked: [WorkspaceObjectEntry]) {
        guard !ranked.isEmpty else { return }
        if let currentId = store.quickOpenSelectedId, let idx = ranked.firstIndex(where: { $0.id == currentId }) {
            let nextIdx = max(0, min(ranked.count - 1, idx + delta))
            store.quickOpenSelectedId = ranked[nextIdx].id
        } else {
            store.quickOpenSelectedId = ranked.first?.id
        }
    }

    private func openSelected(in ranked: [WorkspaceObjectEntry]) {
        guard let target = ranked.first(where: { $0.id == store.quickOpenSelectedId }) ?? ranked.first else {
            return
        }
        Task { await store.openObject(target) }
    }
}
