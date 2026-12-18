import Foundation
import Keystore_iOS

extension SettingsManagerProtocol {
    /// Whether onboarding asks for the name and the theme on one screen (Minimal) rather than the theme first.
    var isMinimalOnboardingEnabled: Bool {
        bool(for: SettingsKey.minimalOnboardingEnabled.rawValue) ?? true
    }
}
