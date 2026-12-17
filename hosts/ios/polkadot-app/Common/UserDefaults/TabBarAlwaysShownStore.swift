import Foundation
import AsyncExtensions
import Keystore_iOS

protocol TabBarAlwaysShownProviding {
    func stream() -> AnyAsyncSequence<Bool>
    func save(isEnabled: Bool)
}

final class TabBarAlwaysShownStore: TabBarAlwaysShownProviding {
    static let shared = TabBarAlwaysShownStore()

    private let settingsManager: SettingsManagerProtocol
    private let subject: AsyncCurrentValueSubject<Bool>

    init(settingsManager: SettingsManagerProtocol = SettingsManager.shared) {
        self.settingsManager = settingsManager

        let stored = settingsManager.bool(for: SettingsKey.tabBarAlwaysShownEnabled.rawValue) ?? true
        subject = AsyncCurrentValueSubject<Bool>(stored)
    }

    func stream() -> AnyAsyncSequence<Bool> {
        subject.eraseToAnyAsyncSequence()
    }

    func save(isEnabled: Bool) {
        settingsManager.set(value: isEnabled, for: .tabBarAlwaysShownEnabled)
        subject.send(isEnabled)
    }
}
