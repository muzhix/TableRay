import AppKit
import SwiftUI

/// Pure width-clamping helper for resizable workspace side panels (`sidebar` and `inspector`).
public enum WorkspaceSplitLayoutHelper {
    public static func clampedWidth(
        baseWidth: CGFloat,
        dragDelta: CGFloat,
        minWidth: CGFloat,
        maxWidth: CGFloat,
        isLeadingPanel: Bool
    ) -> CGFloat {
        let signedDelta = isLeadingPanel ? dragDelta : -dragDelta
        return min(maxWidth, max(minWidth, baseWidth + signedDelta))
    }
}

/// Deterministic 1 pt hairline divider with a generous 7 pt drag target and native resize cursor.
/// Avoids SwiftUI `HSplitView` width-reset and vertical-collapse bugs when toggling side panels.
struct WorkspaceSplitDivider: View {
    enum PanelSide {
        case leading
        case trailing
    }

    @Binding var width: CGFloat
    let minWidth: CGFloat
    let maxWidth: CGFloat
    let side: PanelSide

    @State private var dragStartWidth: CGFloat?
    @State private var isHovering = false

    var body: some View {
        Rectangle()
            .fill(SemanticTokens.separator)
            .frame(width: 1)
            .frame(maxHeight: .infinity)
            .overlay {
                Color.clear
                    .frame(width: 7)
                    .frame(maxHeight: .infinity)
                    .contentShape(Rectangle())
                    .onHover { hovering in
                        updateCursor(hovering: hovering)
                    }
                    .gesture(
                        DragGesture(minimumDistance: 1, coordinateSpace: .global)
                            .onChanged { value in
                                let base = dragStartWidth ?? width
                                if dragStartWidth == nil {
                                    dragStartWidth = base
                                }
                                width = WorkspaceSplitLayoutHelper.clampedWidth(
                                    baseWidth: base,
                                    dragDelta: value.translation.width,
                                    minWidth: minWidth,
                                    maxWidth: maxWidth,
                                    isLeadingPanel: side == .leading
                                )
                            }
                            .onEnded { _ in
                                dragStartWidth = nil
                            }
                    )
            }
            .onDisappear {
                updateCursor(hovering: false)
            }
    }

    private func updateCursor(hovering: Bool) {
        if hovering, !isHovering {
            isHovering = true
            NSCursor.resizeLeftRight.push()
        } else if !hovering, isHovering {
            isHovering = false
            NSCursor.pop()
        }
    }
}
