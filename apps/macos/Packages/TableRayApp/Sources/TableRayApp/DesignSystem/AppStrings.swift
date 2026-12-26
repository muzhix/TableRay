import Foundation

/// Exclusive `Bundle.module` localization lookup for `TableRayApp` (`Localizable.xcstrings`, ADR-0004).
public enum AppStrings {
    public static func localized(_ key: String) -> String {
        NSLocalizedString(key, bundle: .module, comment: "")
    }
}
