import Foundation
import Coinage
import AsyncExtensions
@preconcurrency import Keystore_iOS

/// App-side implementation of ``CoinageRecyclingStrategyProviding`` backed by `StackSettingsManager`.
/// One per stack (not per-account), so a choice on one never changes how coins are spent on another. Defaults to
/// ``RecyclingStrategyType/balanced``.
final class CoinageRecyclingStrategyStore: CoinageRecyclingStrategyProviding {
    /// Shared instance so the Settings chooser and the running evaluator observe the same change
    /// subject — a strategy change made in Settings re-gates the wallet immediately.
    static let shared = CoinageRecyclingStrategyStore()

    private let settingsManager: SettingsManagerProtocol
    private let subject: AsyncCurrentValueSubject<RecyclingStrategyType>

    init(settingsManager: SettingsManagerProtocol = StackSettingsManager.shared) {
        self.settingsManager = settingsManager

        let stored = settingsManager.string(for: .coinageRecyclingStrategy)
            .flatMap(RecyclingStrategyType.init(rawValue:)) ?? .balanced
        subject = AsyncCurrentValueSubject<RecyclingStrategyType>(stored)
    }

    var strategy: RecyclingStrategyType {
        subject.value
    }

    func strategyStream() -> AnyAsyncSequence<RecyclingStrategyType> {
        subject.eraseToAnyAsyncSequence()
    }

    func save(strategy: RecyclingStrategyType) {
        settingsManager.set(string: strategy.rawValue, for: .coinageRecyclingStrategy)
        subject.send(strategy)
    }
}
