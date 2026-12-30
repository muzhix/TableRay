import AppKit
import SwiftUI

/// Non-activating AppKit child floating panel displaying ranked `SqlCompletionItem`s anchored
/// to the caret of `SqlTextKit2TextView` without ever stealing keyboard focus or interfering
/// with macOS Chinese/Japanese IME composition (`DESIGN.md §6.2`, `M4-09`).
@MainActor
final class SqlCompletionPanelController {
    private var panel: NSPanel?
    private var hostingView: NSHostingView<SqlCompletionListView>?
    private var notificationTokens: [NSObjectProtocol] = []
    private var localMouseMonitor: Any?
    private(set) var items: [SqlCompletionItem] = []
    private(set) var selectedIndex: Int = 0
    var onSelectItem: ((SqlCompletionItem) -> Void)?
    var onExternalDismiss: (() -> Void)?

    var panelWindow: NSWindow? {
        panel
    }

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
        hostingView?.frame = NSRect(origin: .zero, size: frame.size)
        if targetPanel.parent !== parentWindow {
            targetPanel.parent?.removeChildWindow(targetPanel)
            parentWindow.addChildWindow(targetPanel, ordered: .above)
        }
        installDismissMonitors(for: parentWindow)
        targetPanel.orderFront(nil)
    }

    func moveSelection(delta: Int) {
        guard !items.isEmpty else { return }
        selectedIndex = (selectedIndex + delta + items.count) % items.count
        updateContentView()
    }

    func dismiss() {
        tearDownMonitorsAndObservers()
        items = []
        selectedIndex = 0
        if let panel {
            panel.parent?.removeChildWindow(panel)
            panel.orderOut(nil)
        }
    }

    private func triggerExternalDismiss() {
        if let onExternalDismiss {
            onExternalDismiss()
        } else {
            dismiss()
        }
    }

    private func installDismissMonitors(for parentWindow: NSWindow) {
        tearDownMonitorsAndObservers()
        let center = NotificationCenter.default
        let windowEvents: [Notification.Name] = [
            NSWindow.didResignKeyNotification,
            NSWindow.willCloseNotification,
            NSWindow.willMiniaturizeNotification,
            NSWindow.didMoveNotification,
            NSWindow.didResizeNotification,
        ]
        notificationTokens = windowEvents.map { name in
            center.addObserver(forName: name, object: parentWindow, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.triggerExternalDismiss()
                }
            }
        }
        notificationTokens.append(
            center.addObserver(
                forName: NSApplication.didResignActiveNotification,
                object: NSApplication.shared,
                queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.triggerExternalDismiss()
                }
            }
        )
        localMouseMonitor = NSEvent.addLocalMonitorForEvents(
            matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown]
        ) { [weak self] event in
            MainActor.assumeIsolated {
                self?.handleLocalMouseDown(in: event.window)
            }
            return event
        }
    }

    func handleLocalMouseDown(in eventWindow: NSWindow?) {
        guard isVisible else { return }
        if eventWindow !== panel {
            triggerExternalDismiss()
        }
    }

    private func tearDownMonitorsAndObservers() {
        let center = NotificationCenter.default
        for token in notificationTokens {
            center.removeObserver(token)
        }
        notificationTokens.removeAll()
        if let monitor = localMouseMonitor {
            NSEvent.removeMonitor(monitor)
            localMouseMonitor = nil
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
            hosting.autoresizingMask = [.width, .height]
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
                VStack(spacing: 1) {
                    ForEach(Array(items.enumerated()), id: \.element.id) { idx, item in
                        let isSelected = idx == selectedIndex
                        Button {
                            onPick(item)
                        } label: {
                            HStack(spacing: 8) {
                                Text(item.kind.rawValue)
                                    .font(.system(size: 10, weight: .semibold))
                                    .foregroundStyle(
                                        isSelected ? SemanticTokens.onAccentForeground : kindColor(item.kind)
                                    )
                                    .padding(.horizontal, 5)
                                    .padding(.vertical, 1.5)
                                    .background(
                                        isSelected
                                            ? SemanticTokens.onAccentForeground.opacity(0.18)
                                            : SemanticTokens.semanticChipFill(kindNSColor(item.kind)),
                                        in: RoundedRectangle(cornerRadius: 4)
                                    )
                                    .frame(width: 48)
                                Text(verbatim: item.label)
                                    .font(.system(size: 12, design: .monospaced))
                                    .foregroundStyle(
                                        isSelected ? SemanticTokens.onAccentForeground : SemanticTokens.primaryText
                                    )
                                    .lineLimit(1)
                                Spacer(minLength: 4)
                                if let detail = item.detail, !detail.isEmpty {
                                    Text(verbatim: detail)
                                        .font(.system(size: 10.5, design: .monospaced))
                                        .foregroundStyle(
                                            isSelected
                                                ? SemanticTokens.onAccentForeground.opacity(0.85)
                                                : SemanticTokens.tertiaryText
                                        )
                                        .lineLimit(1)
                                }
                            }
                            .padding(.horizontal, 8)
                            .frame(height: 23)
                            .background(
                                isSelected ? SemanticTokens.interactiveAccent : Color.clear,
                                in: RoundedRectangle(cornerRadius: 5)
                            )
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .id(item.id)
                    }
                }
                .padding(4)
            }
            .onChange(of: selectedIndex) { _, newIdx in
                guard newIdx >= 0, newIdx < items.count else { return }
                proxy.scrollTo(items[newIdx].id, anchor: .center)
            }
        }
        .background(SemanticTokens.floatingOverlaySurface, in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(SemanticTokens.borderDefault, lineWidth: 0.75)
        )
    }

    private func kindNSColor(_ kind: SqlCompletionItem.Kind) -> NSColor {
        switch kind {
        case .keyword: .systemBlue
        case .schema: .systemTeal
        case .table: .systemGreen
        case .column: .systemOrange
        }
    }

    private func kindColor(_ kind: SqlCompletionItem.Kind) -> Color {
        Color(nsColor: kindNSColor(kind))
    }
}
