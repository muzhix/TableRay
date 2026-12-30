import AppKit
import Foundation

/// Application-wide appearance preference (`DESIGN.md §3.1.1`).
public enum AppAppearanceMode: String, Sendable, CaseIterable, Identifiable {
    case system
    case light
    case dark

    public var id: String { rawValue }

    public var displayTitle: String {
        switch self {
        case .system: "跟随系统"
        case .light: "浅色"
        case .dark: "深色"
        }
    }
}

/// Coordinates `NSApplication.shared.appearance` across all SwiftUI scenes, AppKit controls,
/// menus, and panels while preserving macOS Increase Contrast accessibility variants (`DESIGN.md §3.1.1`).
@MainActor
public final class AppearanceController {
    public static let shared = AppearanceController()

    public private(set) var currentMode: AppAppearanceMode = .system
    private var accessibilityObserver: NSObjectProtocol?

    private init() {}

    /// Pure mapping from `(mode, increaseContrast)` to the target `NSAppearance.Name`.
    /// Returning `nil` delegates live tracking (light/dark schedule + Increase Contrast) to macOS.
    public static func resolvedNSAppearanceName(
        for mode: AppAppearanceMode,
        increaseContrast: Bool
    ) -> NSAppearance.Name? {
        switch mode {
        case .system:
            nil
        case .light:
            increaseContrast ? .accessibilityHighContrastAqua : .aqua
        case .dark:
            increaseContrast ? .accessibilityHighContrastDarkAqua : .darkAqua
        }
    }

    public func apply(mode: AppAppearanceMode) {
        currentMode = mode
        installAccessibilityObserverIfNeeded()
        applyResolvedAppearance()
    }

    private func installAccessibilityObserverIfNeeded() {
        guard accessibilityObserver == nil else { return }
        accessibilityObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.applyResolvedAppearance()
            }
        }
    }

    private func applyResolvedAppearance() {
        guard let app = NSApp else { return }
        let increaseContrast = NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast
        let resolvedName = Self.resolvedNSAppearanceName(
            for: currentMode,
            increaseContrast: increaseContrast
        )
        app.appearance = resolvedName.flatMap(NSAppearance.init(named:))
    }
}
