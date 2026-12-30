import AppKit
import Foundation
import Observation

/// Data / Structure / Index / SQL-result grid row height density preference (`DESIGN.md §3.3`).
public enum GridRowDensity: String, Sendable, CaseIterable, Identifiable {
    case compact
    case standard
    case comfortable

    public var id: String { rawValue }

    public var displayTitle: String {
        switch self {
        case .compact: "紧凑 (23 pt)"
        case .standard: "标准 (26 pt)"
        case .comfortable: "舒适 (28 pt)"
        }
    }

    public var rowHeight: CGFloat {
        switch self {
        case .compact: SemanticTokens.compactRowHeight
        case .standard: SemanticTokens.defaultGridRowHeight
        case .comfortable: SemanticTokens.comfortableRowHeight
        }
    }
}

/// Allowed typography bounds for desktop preferences (`DESIGN.md §3.2`).
public enum AppPreferenceDefaults {
    public static let allowedGridFontSizes: [CGFloat] = [11, 12, 13, 14]
    public static let allowedSqlFontSizes: [CGFloat] = [11, 12, 13, 14, 16]
    public static let defaultGridFontSize: CGFloat = 12
    public static let defaultSqlFontSize: CGFloat = 13

    public static func clampedGridFontSize(_ value: CGFloat) -> CGFloat {
        allowedGridFontSizes.contains(value) ? value : defaultGridFontSize
    }

    public static func clampedSqlFontSize(_ value: CGFloat) -> CGFloat {
        allowedSqlFontSizes.contains(value) ? value : defaultSqlFontSize
    }
}

/// Channel-isolated desktop UI preferences persisted in `UserDefaults` (`ADR-0004`, `DESIGN.md §3.1`).
@MainActor
@Observable
public final class AppPreferencesStore {
    public let channelEnv: ChannelEnvironment

    @ObservationIgnored private let userDefaults: UserDefaults
    @ObservationIgnored private let applySideEffects: Bool
    @ObservationIgnored private let keyPrefix: String

    public var appearanceMode: AppAppearanceMode {
        didSet {
            guard oldValue != appearanceMode else { return }
            userDefaults.set(appearanceMode.rawValue, forKey: storageKey("appearanceMode"))
            if applySideEffects {
                AppearanceController.shared.apply(mode: appearanceMode)
            }
        }
    }

    public var menuBarVisibility: MenuBarVisibilityPreference {
        didSet {
            guard oldValue != menuBarVisibility else { return }
            userDefaults.set(menuBarVisibility.rawValue, forKey: storageKey("menuBarVisibility"))
            if applySideEffects {
                StatusBarController.shared.updatePreference(menuBarVisibility)
            }
        }
    }

    public var hideConnectionCenterOnWorkspaceOpen: Bool {
        didSet {
            guard oldValue != hideConnectionCenterOnWorkspaceOpen else { return }
            userDefaults.set(
                hideConnectionCenterOnWorkspaceOpen,
                forKey: storageKey("hideConnectionCenterOnWorkspaceOpen")
            )
        }
    }

    public var gridRowDensity: GridRowDensity {
        didSet {
            guard oldValue != gridRowDensity else { return }
            userDefaults.set(gridRowDensity.rawValue, forKey: storageKey("gridRowDensity"))
        }
    }

    public var gridFontSize: CGFloat {
        didSet {
            let clamped = AppPreferenceDefaults.clampedGridFontSize(gridFontSize)
            if clamped != gridFontSize {
                gridFontSize = clamped
                return
            }
            guard oldValue != gridFontSize else { return }
            userDefaults.set(Double(gridFontSize), forKey: storageKey("gridFontSize"))
        }
    }

    public var sqlDefaultFontSize: CGFloat {
        didSet {
            let clamped = AppPreferenceDefaults.clampedSqlFontSize(sqlDefaultFontSize)
            if clamped != sqlDefaultFontSize {
                sqlDefaultFontSize = clamped
                return
            }
            guard oldValue != sqlDefaultFontSize else { return }
            userDefaults.set(Double(sqlDefaultFontSize), forKey: storageKey("sqlDefaultFontSize"))
        }
    }

    public init(
        channelEnv: ChannelEnvironment = .current(),
        userDefaults: UserDefaults = .standard,
        applySideEffects: Bool = true
    ) {
        self.channelEnv = channelEnv
        self.userDefaults = userDefaults
        self.applySideEffects = applySideEffects
        keyPrefix = "\(channelEnv.bundleIdentifier).prefs"

        let savedAppearance = userDefaults.string(forKey: "\(keyPrefix).appearanceMode")
        appearanceMode = savedAppearance.flatMap(AppAppearanceMode.init(rawValue:)) ?? .system

        let savedMenuBar = userDefaults.string(forKey: "\(keyPrefix).menuBarVisibility")
        menuBarVisibility = savedMenuBar.flatMap(MenuBarVisibilityPreference.init(rawValue:)) ?? .whenMinimized

        hideConnectionCenterOnWorkspaceOpen = userDefaults.bool(
            forKey: "\(keyPrefix).hideConnectionCenterOnWorkspaceOpen"
        )

        let savedDensity = userDefaults.string(forKey: "\(keyPrefix).gridRowDensity")
        gridRowDensity = savedDensity.flatMap(GridRowDensity.init(rawValue:)) ?? .standard

        let savedGridFont = userDefaults.object(forKey: "\(keyPrefix).gridFontSize") as? Double
        gridFontSize = AppPreferenceDefaults.clampedGridFontSize(
            savedGridFont.map { CGFloat($0) } ?? AppPreferenceDefaults.defaultGridFontSize
        )

        let savedSqlFont = userDefaults.object(forKey: "\(keyPrefix).sqlDefaultFontSize") as? Double
        sqlDefaultFontSize = AppPreferenceDefaults.clampedSqlFontSize(
            savedSqlFont.map { CGFloat($0) } ?? AppPreferenceDefaults.defaultSqlFontSize
        )
    }

    public func storageKey(_ name: String) -> String {
        "\(keyPrefix).\(name)"
    }

    public func applyRuntimeSideEffects() {
        guard applySideEffects else { return }
        AppearanceController.shared.apply(mode: appearanceMode)
        StatusBarController.shared.updatePreference(menuBarVisibility)
    }
}
