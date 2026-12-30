import AppKit
import Foundation
import SwiftUI
import Testing
@testable import TableRayApp

@MainActor
private struct HostedSqlEditor {
    let window: NSWindow
    let container: SqlEditorContainerNSView
    let textView: SqlTextKit2TextView

    static func make() -> HostedSqlEditor {
        _ = NSApplication.shared
        let window = NSWindow(
            contentRect: NSRect(x: 100, y: 100, width: 720, height: 420),
            styleMask: [.titled, .closable, .resizable],
            backing: .buffered,
            defer: false
        )
        let container = SqlEditorContainerNSView(frame: NSRect(x: 0, y: 0, width: 720, height: 420))
        window.contentView = container
        let textView = container.textView
        textView.completionDialect = .mysql84
        textView.completionMetadataProvider = { Self.sampleMetadata }
        window.makeFirstResponder(textView)
        return HostedSqlEditor(window: window, container: container, textView: textView)
    }

    static let sampleMetadata = SqlCompletionMetadata(
        schemas: ["public"],
        tables: ["orders", "orders_myisam", "empty_orders"],
        columnsByTable: ["orders": ["id", "status", "amount"]]
    )

    func triggerImmediateCompletion(sql: String) async {
        textView.string = sql
        textView.setSelectedRange(NSRange(location: (sql as NSString).length, length: 0))
        textView.scheduleCompletion(immediate: true)
        await textView.completionDebounceTask?.value
    }

    func makeCoordinator() -> SqlEditorViewRepresentable.Coordinator {
        let coordinator = SqlEditorViewRepresentable.Coordinator(
            parent: SqlEditorViewRepresentable(
                text: .constant(""),
                dialect: .mysql84,
                onSelectionChange: { _ in },
                onRunShortcut: {},
                onCancelShortcut: {},
                onEscapeShortcut: {}
            )
        )
        coordinator.containerView = container
        coordinator.textView = textView
        return coordinator
    }

    static func findTextView(in view: NSView) -> SqlTextKit2TextView? {
        if let textView = view as? SqlTextKit2TextView { return textView }
        for subview in view.subviews {
            if let found = findTextView(in: subview) { return found }
        }
        return nil
    }

    static func makeRepresentable(text: String, tabId: String) -> AnyView {
        AnyView(
            SqlEditorViewRepresentable(
                text: .constant(text),
                tabId: tabId,
                dialect: .mysql84,
                completionMetadataProvider: { Self.sampleMetadata },
                onSelectionChange: { _ in },
                onRunShortcut: {},
                onCancelShortcut: {},
                onEscapeShortcut: {}
            )
        )
    }
}

@Suite("SQL Completion Popup Dismissal & Lifecycle", .serialized)
struct SqlCompletionDismissalTests {
    @MainActor
    @Test("Accepting a completion must not immediately re-open the popup via textDidChange debounce")
    func acceptCompletionDoesNotReopen() async throws {
        let hosted = HostedSqlEditor.make()
        let coordinator = hosted.makeCoordinator()
        hosted.textView.delegate = coordinator

        await hosted.triggerImmediateCompletion(sql: "SEL")
        #expect(hosted.textView.completionPanel.isVisible)

        let selected = try #require(hosted.textView.completionPanel.selectedItem)
        hosted.textView.applyCompletion(selected)
        #expect(!hosted.textView.completionPanel.isVisible)

        try? await Task.sleep(for: .milliseconds(180))
        #expect(!hosted.textView.completionPanel.isVisible)
        coordinator.tearDown()
    }

    @MainActor
    @Test("Pressing Escape dismisses completion even when Caps Lock is active and preserves single-layer Esc")
    func escapeWithCapsLockAndSingleLayerSemantics() async throws {
        let hosted = HostedSqlEditor.make()
        var outerEscapeCount = 0
        hosted.textView.onEscapeShortcut = { outerEscapeCount += 1 }

        await hosted.triggerImmediateCompletion(sql: "SEL")
        #expect(hosted.textView.completionPanel.isVisible)

        let escWithCapsLock = try #require(NSEvent.keyEvent(
            with: .keyDown,
            location: .zero,
            modifierFlags: .capsLock,
            timestamp: 0,
            windowNumber: hosted.window.windowNumber,
            context: nil,
            characters: "\u{1B}",
            charactersIgnoringModifiers: "\u{1B}",
            isARepeat: false,
            keyCode: 53
        ))
        hosted.textView.keyDown(with: escWithCapsLock)
        #expect(!hosted.textView.completionPanel.isVisible)
        #expect(outerEscapeCount == 0)

        hosted.textView.keyDown(with: escWithCapsLock)
        #expect(outerEscapeCount == 1)
    }

    @MainActor
    @Test("NumPad Enter accepts completion even with .numericPad modifier flag")
    func numPadEnterAcceptsCompletion() async throws {
        let hosted = HostedSqlEditor.make()

        await hosted.triggerImmediateCompletion(sql: "SEL")
        #expect(hosted.textView.completionPanel.isVisible)

        let numPadEnter = try #require(NSEvent.keyEvent(
            with: .keyDown,
            location: .zero,
            modifierFlags: .numericPad,
            timestamp: 0,
            windowNumber: hosted.window.windowNumber,
            context: nil,
            characters: "\u{03}",
            charactersIgnoringModifiers: "\u{03}",
            isARepeat: false,
            keyCode: 76
        ))
        hosted.textView.keyDown(with: numPadEnter)
        #expect(hosted.textView.string == "SELECT")
        #expect(!hosted.textView.completionPanel.isVisible)
    }

    @MainActor
    @Test("Removing editor from window detaches and hides completion panel so it cannot be orphaned")
    func removingEditorFromWindowDismissesPanel() async {
        let hosted = HostedSqlEditor.make()

        await hosted.triggerImmediateCompletion(sql: "SEL")
        #expect(hosted.textView.completionPanel.isVisible)
        #expect(!(hosted.window.childWindows ?? []).isEmpty)

        hosted.container.removeFromSuperview()
        #expect(!hosted.textView.completionPanel.isVisible)
        #expect((hosted.window.childWindows ?? []).isEmpty)
    }

    @MainActor
    @Test("SwiftUI switching from SQL tab to empty SQL tab or table tab dismisses and detaches completion")
    func swiftUiTabSwitchAndDismantleDismissCompletion() async throws {
        _ = NSApplication.shared
        let window = NSWindow(
            contentRect: NSRect(x: 100, y: 100, width: 720, height: 420),
            styleMask: [.titled, .closable, .resizable],
            backing: .buffered,
            defer: false
        )
        let hosting = NSHostingView(rootView: HostedSqlEditor.makeRepresentable(text: "SEL", tabId: "sql-1"))
        hosting.frame = NSRect(x: 0, y: 0, width: 720, height: 420)
        window.contentView = hosting
        hosting.layoutSubtreeIfNeeded()

        let textView = try #require(HostedSqlEditor.findTextView(in: hosting))
        window.makeFirstResponder(textView)
        textView.scheduleCompletion(immediate: true)
        await textView.completionDebounceTask?.value
        #expect(textView.completionPanel.isVisible)

        hosting.rootView = HostedSqlEditor.makeRepresentable(text: "", tabId: "sql-2")
        hosting.layoutSubtreeIfNeeded()
        #expect(textView.string.isEmpty)
        #expect(!textView.completionPanel.isVisible)

        textView.string = "SEL"
        textView.setSelectedRange(NSRange(location: 3, length: 0))
        textView.scheduleCompletion(immediate: true)
        await textView.completionDebounceTask?.value
        #expect(textView.completionPanel.isVisible)

        hosting.rootView = AnyView(EmptyView())
        hosting.layoutSubtreeIfNeeded()
        #expect(!textView.completionPanel.isVisible)
        #expect((window.childWindows ?? []).isEmpty)
    }

    @MainActor
    @Test("Left arrow and Command shortcuts dismiss completion popup")
    func cursorNavigationAndCmdShortcutDismissCompletion() async throws {
        let hosted = HostedSqlEditor.make()

        await hosted.triggerImmediateCompletion(sql: "SELECT * FROM ord")
        #expect(hosted.textView.completionPanel.isVisible)

        let leftArrowScalar = try #require(UnicodeScalar(NSLeftArrowFunctionKey))
        let leftArrow = try #require(NSEvent.keyEvent(
            with: .keyDown,
            location: .zero,
            modifierFlags: [.numericPad, .function],
            timestamp: 0,
            windowNumber: hosted.window.windowNumber,
            context: nil,
            characters: String(leftArrowScalar),
            charactersIgnoringModifiers: String(leftArrowScalar),
            isARepeat: false,
            keyCode: 123
        ))
        hosted.textView.keyDown(with: leftArrow)
        #expect(!hosted.textView.completionPanel.isVisible)

        await hosted.triggerImmediateCompletion(sql: "SELECT * FROM ord")
        #expect(hosted.textView.completionPanel.isVisible)

        let cmdA = try #require(NSEvent.keyEvent(
            with: .keyDown,
            location: .zero,
            modifierFlags: .command,
            timestamp: 0,
            windowNumber: hosted.window.windowNumber,
            context: nil,
            characters: "a",
            charactersIgnoringModifiers: "a",
            isARepeat: false,
            keyCode: 0
        ))
        hosted.textView.keyDown(with: cmdA)
        #expect(!hosted.textView.completionPanel.isVisible)
    }

    @MainActor
    @Test("Outside mouse click and cancelOperation dismiss completion, while clicking inside panel preserves it")
    func outsideClickAndCancelOperationDismissCompletion() async {
        let hosted = HostedSqlEditor.make()

        await hosted.triggerImmediateCompletion(sql: "SELECT * FROM ord")
        #expect(hosted.textView.completionPanel.isVisible)

        // Clicking inside the completion panel itself must not dismiss before onPick runs.
        hosted.textView.completionPanel.handleLocalMouseDown(in: hosted.textView.completionPanel.panelWindow)
        #expect(hosted.textView.completionPanel.isVisible)

        // Clicking anywhere else in the workspace window dismisses the completion popup.
        hosted.textView.completionPanel.handleLocalMouseDown(in: hosted.window)
        #expect(!hosted.textView.completionPanel.isVisible)

        await hosted.triggerImmediateCompletion(sql: "SEL")
        #expect(hosted.textView.completionPanel.isVisible)
        hosted.textView.cancelOperation(nil)
        #expect(!hosted.textView.completionPanel.isVisible)
    }

    @MainActor
    @Test("Clearing text, window/app lifecycle notifications, and scrolling dismiss completion popup")
    func lifecycleAndScrollDismissCompletion() async {
        let hosted = HostedSqlEditor.make()
        let coordinator = hosted.makeCoordinator()
        coordinator.observeScrollBounds(of: hosted.container.scrollView)

        await hosted.triggerImmediateCompletion(sql: "SEL")
        hosted.textView.string = ""
        hosted.textView.setSelectedRange(NSRange(location: 0, length: 0))
        hosted.textView.scheduleCompletion(immediate: false)
        #expect(!hosted.textView.completionPanel.isVisible)

        for (name, object) in [
            (NSWindow.didResignKeyNotification, hosted.window as AnyObject),
            (NSApplication.didResignActiveNotification, NSApplication.shared as AnyObject),
            (NSWindow.willCloseNotification, hosted.window as AnyObject),
            (NSView.boundsDidChangeNotification, hosted.container.scrollView.contentView as AnyObject),
        ] {
            await hosted.triggerImmediateCompletion(sql: "SEL")
            #expect(hosted.textView.completionPanel.isVisible)
            NotificationCenter.default.post(name: name, object: object)
            #expect(!hosted.textView.completionPanel.isVisible)
        }
        coordinator.tearDown()
    }
}
