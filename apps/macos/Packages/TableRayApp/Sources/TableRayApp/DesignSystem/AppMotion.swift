import AppKit
import SwiftUI

/// Centralized Reduce Motion helper (`DESIGN.md §8.1`, `M5-09`).
/// Collapses drawer, popover, and pane transitions to instant zero-displacement updates
/// whenever macOS "Reduce Motion" is enabled.
public enum AppMotion {
    @MainActor
    public static var isSystemReduceMotionEnabled: Bool {
        NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    }

    @MainActor
    public static func animation(
        _ base: Animation = .easeInOut(duration: 0.16),
        reduceMotionOverride: Bool? = nil
    ) -> Animation? {
        let reduced = reduceMotionOverride ?? isSystemReduceMotionEnabled
        return reduced ? nil : base
    }

    @MainActor
    public static func perform(
        _ base: Animation = .easeInOut(duration: 0.16),
        reduceMotionOverride: Bool? = nil,
        _ body: () -> Void
    ) {
        if let anim = animation(base, reduceMotionOverride: reduceMotionOverride) {
            withAnimation(anim, body)
        } else {
            body()
        }
    }
}
