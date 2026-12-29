import AppKit
import Testing
@testable import TableRayApp

@Suite("Grid Selection and Focused Cell Highlight")
struct GridSelectionHighlightTests {
    @MainActor
    @Test("TableRayGridRowView keeps normal interior background style to avoid text inversion")
    func rowViewNeverInvertsInteriorBackground() {
        let rowView = TableRayGridRowView()
        rowView.isSelected = true
        rowView.isEmphasized = true
        #expect(rowView.interiorBackgroundStyle == .normal)

        rowView.isEmphasized = false
        #expect(rowView.interiorBackgroundStyle == .normal)
    }

    @MainActor
    @Test("Focused cell toggles active/inactive border and preserves draft badge background")
    func focusedCellHighlightAndDraftBadgeLayering() {
        let cell = TableRayGridCellView(frame: NSRect(x: 0, y: 0, width: 120, height: 26))

        cell.setFocusedCellHighlight(true, isEmphasized: true)
        #expect(cell.layer?.borderWidth == 1.5)
        #expect(cell.layer?.backgroundColor != nil)

        cell.setRowSelectionEmphasis(isSelected: true, isEmphasized: false)
        #expect(cell.layer?.borderWidth == 1.0)
        #expect(cell.layer?.backgroundColor != nil)

        // Draft badge keeps its semantic left accent and background even when focused
        cell.applyDraftBadge(.modified, showLeftAccent: true)
        cell.setFocusedCellHighlight(true, isEmphasized: true)
        #expect(cell.layer?.borderWidth == 1.5)
        #expect(cell.leftAccentLayer.isHidden == false)
        #expect(cell.layer?.backgroundColor != nil)

        cell.setFocusedCellHighlight(false, isEmphasized: true)
        #expect(cell.layer?.borderWidth == 0)
        #expect(cell.leftAccentLayer.isHidden == false)
    }

    @MainActor
    @Test("Row number gutter highlights on selected row and dims when unemphasized")
    func rowNumberGutterHighlight() {
        let gutter = TableRayGridCellView(frame: NSRect(x: 0, y: 0, width: 48, height: 26))
        gutter.setRowNumberGutter(true, isSelected: true, isEmphasized: true)
        #expect(gutter.label.textColor == .controlAccentColor)
        #expect(gutter.label.font == SemanticTokens.gridRowNumberSelectedNSFont)

        gutter.setRowSelectionEmphasis(isSelected: true, isEmphasized: false)
        #expect(gutter.label.textColor == .secondaryLabelColor)
        #expect(gutter.label.font == SemanticTokens.gridRowNumberSelectedNSFont)

        gutter.setRowSelectionEmphasis(isSelected: false, isEmphasized: true)
        #expect(gutter.label.textColor == .tertiaryLabelColor)
        #expect(gutter.label.font == SemanticTokens.gridRowNumberNSFont)
    }
}
