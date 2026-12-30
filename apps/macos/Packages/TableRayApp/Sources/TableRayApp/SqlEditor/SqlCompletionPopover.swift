import AppKit
import SwiftUI

/// Non-activating AppKit child floating panel displaying ranked `SqlCompletionItem`s anchored
/// to the caret of `SqlTextKit2TextView` without ever stealing keyboard focus or interfering
/// with macOS Chinese/Japanese IME composition (`DESIGN.md §6.2`, `M4-09`).
@MainActor
final class SqlCompletionPanelController {
    private var panel: NSPanel?
    private var hostingView: NSHostingView<SqlCompletionListView>?
    private(set) var items: [SqlCompletionItem] = []
    private(set) var selectedIndex: Int = 0
    var onSelectItem: ((SqlCompletionItem) -> Void)?

    var isVisible: Bool {
        panel?.isVisible ?? false
    }

    var selectedItem: SqlCompletionItem? {
        guard selectedIndex >= 0, selectedIndex < items.count else { return nil }
        return items[selectedIndex]
    }

    func show(items newItems: [SqlCompletionItem], anchoredTo screenRect: NSRect, parentWindow: NSWindow) {
        guard !newItems.isEmpty else {
            dismiss()
            return
        }
        items = newItems
        selectedIndex = 0

        let rowHeight: CGFloat = 24
        let height = min(220, CGFloat(newItems.count) * rowHeight + 10)
        let width: CGFloat = 310
        var originX = screenRect.minX
        var originY = screenRect.minY - height - 4

        if let screen = parentWindow.screen?.visibleFrame {
            if originX + width > screen.maxX {
                originX = max(screen.minX, screen.maxX - width - 8)
            }
            if originY < screen.minY {
                originY = screenRect.maxY + 4
            }
        }

        let frame = NSRect(x: originX, y: originY, width: width, height: height)
        let targetPanel = ensurePanel()
        updateContentView()
        targetPanel.setFrame(frame, display: true)
        if targetPanel.parent !== parentWindow {
            targetPanel.parent?.removeChildWindow(targetPanel)
            parentWindow.addChildWindow(targetPanel, ordered: .above)
        }
        targetPanel.orderFront(nil)
    }

    func moveSelection(delta: Int) {
        guard !items.isEmpty else { return }
        selectedIndex = (selectedIndex + delta + items.count) % items.count
        updateContentView()
    }

    func dismiss() {
        items = []
        selectedIndex = 0
        if let panel {
            panel.parent?.removeChildWindow(panel)
            panel.orderOut(nil)
        }
    }

    private func ensurePanel() -> NSPanel {
        if let existing = panel {
            return existing
        }
        let newPanel = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: 310, height: 160),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        newPanel.isFloatingPanel = true
        newPanel.hidesOnDeactivate = true
        newPanel.becomesKeyOnlyIfNeeded = true
        newPanel.isOpaque = false
        newPanel.backgroundColor = .clear
        newPanel.hasShadow = true
        panel = newPanel
        return newPanel
    }

    private func updateContentView() {
        let view = SqlCompletionListView(
            items: items,
            selectedIndex: selectedIndex,
            onPick: { [weak self] item in
                self?.onSelectItem?(item)
            }
        )
        if let hostingView {
            hostingView.rootView = view
        } else {
            let hosting = NSHostingView(rootView: view)
            panel?.contentView = hosting
            hostingView = hosting
        }
    }
}

private struct SqlCompletionListView: View {
    let items: [SqlCompletionItem]
    let selectedIndex: Int
    let onPick: (SqlCompletionItem) -> Void

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(spacing: 1) {
                    ForEach(Array(items.enumerated()), id: \.element.id) { idx, item in
                        let isSelected = idx == selectedIndex
                        Button {
                            onPick(item)
                        } label: {
                            HStack(spacing: 8) {
                                Text(item.kind.rawValue)
                                    .font(.system(size: 10, weight: .semibold))
                                    .foregroundStyle(isSelected ? Color.white : kindColor(item.kind))
                                    .padding(.horizontal, 5)
                                    .padding(.vertical, 1.5)
                                    .background(
                                        isSelected ? Color.white.opacity(0.22) : kindColor(item.kind).opacity(0.14),
                                        in: RoundedRectangle(cornerRadius: 4)
                                    )
                                    .frame(width: 48)
                                Text(verbatim: item.label)
                                    .font(.system(size: 12, design: .monospaced))
                                    .foregroundStyle(isSelected ? Color.white : SemanticTokens.primaryText)
                                    .lineLimit(1)
                                Spacer(minLength: 4)
                                if let detail = item.detail, !detail.isEmpty {
                                    Text(verbatim: detail)
                                        .font(.system(size: 10.5, design: .monospaced))
                                        .foregroundStyle(
                                            isSelected ? Color.white.opacity(0.85) : SemanticTokens.tertiaryText
                                        )
                                        .lineLimit(1)
                                }
                            }
                            .padding(.horizontal, 8)
                            .frame(height: 23)
                            .background(
                                isSelected ? Color.accentColor : Color.clear,
                                in: RoundedRectangle(cornerRadius: 5)
                            )
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .id(idx)
                    }
                }
                .padding(4)
            }
            .onChange(of: selectedIndex) { _, newIdx in
                proxy.scrollTo(newIdx, anchor: .center)
            }
        }
        .background(SemanticTokens.controlBackground, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.separator.opacity(0.8), lineWidth: 0.75)
        )
    }

    private func kindColor(_ kind: SqlCompletionItem.Kind) -> Color {
        switch kind {
        case .keyword: SemanticTokens.environmentDev
        case .schema: SemanticTokens.environmentTest
        case .table: SemanticTokens.successAccent
        case .column: SemanticTokens.warningAccent
        }
    }
}
