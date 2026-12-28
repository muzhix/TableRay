import AppKit
import Foundation
import SwiftUI
import Testing
@testable import TableRayApp

@Suite("Inline Edit Tab Navigation AppKit Regression")
struct InlineEditTabAppKitTests {
    private func sampleCapability() -> AppTableEditCapability {
        let target = AppObjectIdentity(
            connectionId: "conn_tab_test",
            configRevision: 1,
            accountContext: "rw@127.0.0.1",
            database: "sales_dev",
            schema: nil,
            objectType: .table,
            objectName: "orders"
        )
        return AppTableEditCapability(
            target: target,
            schemaDigest: "digest_tab_v1",
            editable: true,
            readOnlyReason: nil,
            primaryKeyColumns: ["id"],
            columns: [
                AppColumnEditInfo(
                    meta: AppColumnMeta(ordinal: 0, name: "id", dialectType: "bigint unsigned", nullable: false),
                    isPrimaryKey: true,
                    isGenerated: false,
                    isAutoIncrementOrIdentity: false,
                    hasDefault: false,
                    editMode: .readOnly(reason: "PK")
                ),
                AppColumnEditInfo(
                    meta: AppColumnMeta(ordinal: 1, name: "order_no", dialectType: "varchar(64)", nullable: false),
                    isPrimaryKey: false,
                    isGenerated: false,
                    isAutoIncrementOrIdentity: false,
                    hasDefault: false,
                    editMode: .editable
                ),
                AppColumnEditInfo(
                    meta: AppColumnMeta(ordinal: 2, name: "amount", dialectType: "decimal(18,6)", nullable: false),
                    isPrimaryKey: false,
                    isGenerated: false,
                    isAutoIncrementOrIdentity: false,
                    hasDefault: false,
                    editMode: .editable
                ),
            ]
        )
    }

    @MainActor
    private func makeTabEvent(window: NSWindow, shift: Bool = false) -> NSEvent? {
        let char = shift ? "\u{19}" : "\t"
        return NSEvent.keyEvent(
            with: .keyDown,
            location: .zero,
            modifierFlags: shift ? [.shift] : [],
            timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber,
            context: nil,
            characters: char,
            charactersIgnoringModifiers: char,
            isARepeat: false,
            keyCode: 48
        )
    }

    @MainActor
    private func findTableView(in view: NSView) -> TableRayGridTableView? {
        if let table = view as? TableRayGridTableView { return table }
        for sub in view.subviews {
            if let found = findTableView(in: sub) { return found }
        }
        return nil
    }

    @MainActor
    private func mountHostingWindow(store: HostingGridTestStore) -> (NSWindow, NSHostingView<HostingGridTestView>) {
        _ = NSApplication.shared
        let hosting = NSHostingView(rootView: HostingGridTestView(store: store))
        hosting.frame = NSRect(x: 0, y: 0, width: 720, height: 280)
        let window = NSWindow(
            contentRect: hosting.frame,
            styleMask: [.titled, .closable],
            backing: .buffered,
            defer: false
        )
        window.isReleasedWhenClosed = false
        window.contentView = hosting
        window.makeKeyAndOrderFront(nil)
        hosting.layoutSubtreeIfNeeded()
        return (window, hosting)
    }

    @MainActor
    @Test("Tab and Shift+Tab inside SwiftUI NSHostingView commit previous cell and advance inline editor")
    func tabAndShiftTabAdvanceInsideRealSwiftUIHostingView() async {
        let cap = sampleCapability()
        let store = HostingGridTestStore(capability: cap, columns: cap.columns.map(\.meta))
        let (window, hosting) = mountHostingWindow(store: store)
        defer {
            window.makeFirstResponder(nil)
            window.orderOut(nil)
            window.close()
        }
        try? await Task.sleep(for: .milliseconds(50))

        guard let tableView = findTableView(in: hosting),
              let coordinator = tableView.delegate as? GridTableViewRepresentable.Coordinator
        else {
            Issue.record("Failed to locate TableRayGridTableView inside NSHostingView")
            return
        }

        // 1. Edit column 0 (`id`) -> Tab -> commits `11111`, renders `11111`, opens editor on `order_no` (col 1).
        coordinator.startEditingCell(gridRow: 0, columnOrdinal: 0, forceSheet: false, initialTypedText: nil)
        (window.firstResponder as? NSTextView)?.string = "11111"
        coordinator.activeInlineSession?.didModify = true
        if let tab = makeTabEvent(window: window) { window.sendEvent(tab) }
        try? await Task.sleep(for: .milliseconds(80))

        #expect(store.draft.insertedRows[0].cells[0] == .uint64(11111))
        #expect(store.selectedColumnIndex == 1)
        #expect(coordinator.activeInlineSession?.columnOrdinal == 1)
        let idCell = tableView.view(atColumn: 1, row: 0, makeIfNecessary: false) as? TableRayGridCellView
        #expect(idCell?.label.stringValue == "11111")

        // 2. Edit column 1 (`order_no`) -> Tab -> commits `DEV-99`, renders `DEV-99`, opens editor on `amount` (col 2).
        (window.firstResponder as? NSTextView)?.string = "DEV-99"
        coordinator.activeInlineSession?.didModify = true
        if let tab = makeTabEvent(window: window) { window.sendEvent(tab) }
        try? await Task.sleep(for: .milliseconds(80))

        #expect(store.draft.insertedRows[0].cells[1] == .text("DEV-99"))
        #expect(store.selectedColumnIndex == 2)
        #expect(coordinator.activeInlineSession?.columnOrdinal == 2)
        let orderNoCell = tableView.view(atColumn: 2, row: 0, makeIfNecessary: false) as? TableRayGridCellView
        #expect(orderNoCell?.label.stringValue == "DEV-99")

        // 3. Shift+Tab on untouched `amount` -> keeps `amount` unset (`nil`) and returns editor to `order_no` (col 1).
        if let backtab = makeTabEvent(window: window, shift: true) { window.sendEvent(backtab) }
        try? await Task.sleep(for: .milliseconds(80))

        #expect(store.draft.insertedRows[0].cells[2] == nil)
        #expect(store.selectedColumnIndex == 1)
        #expect(coordinator.activeInlineSession?.columnOrdinal == 1)
    }
}

@MainActor
@Observable
private final class HostingGridTestStore {
    let capability: AppTableEditCapability
    let columns: [AppColumnMeta]
    let insertedRowKey: String
    var draft = TableEditDraft()
    var selectedRowIndex: Int? = 0
    var selectedColumnIndex = 0
    var sidebarSearch = ""

    init(capability: AppTableEditCapability, columns: [AppColumnMeta]) {
        self.capability = capability
        self.columns = columns
        var initialDraft = TableEditDraft()
        insertedRowKey = initialDraft.appendInsertedRow(columns: capability.columns)
        draft = initialDraft
    }
}

private struct HostingGridTestView: View {
    @Bindable var store: HostingGridTestStore

    var body: some View {
        HStack(spacing: 0) {
            TextField("过滤对象…", text: $store.sidebarSearch)
                .frame(width: 140)
            GridTableViewRepresentable(
                columns: store.columns,
                rows: [],
                selectedRowIndex: store.selectedRowIndex,
                selectedColumnIndex: store.selectedColumnIndex,
                focusRestoreToken: 0,
                scrollToSelectionToken: 0,
                pageOffset: 0,
                showRowNumbers: true,
                editDraft: store.draft,
                editCapability: store.capability,
                onSelectCell: { row, col in
                    store.selectedRowIndex = row
                    store.selectedColumnIndex = col
                },
                onSpacePressed: {},
                onEscapePressed: {},
                onEditCell: { _, _ in },
                onCommitInlineValue: { _, colOrd, val in
                    if let val {
                        store.draft.updateInsertedCell(
                            clientRowKey: store.insertedRowKey,
                            columnOrdinal: UInt32(colOrd),
                            value: val
                        )
                    }
                }
            )
        }
    }
}
