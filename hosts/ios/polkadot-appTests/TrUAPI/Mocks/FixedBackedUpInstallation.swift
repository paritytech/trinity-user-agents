import AsyncExtensions
import Coinage
@testable import polkadot_app

/// A session whose installation is already backed up.
struct FixedBackedUpInstallation: CoinageBackedUpInstallationProviding {
    let installation: CoinageInstallationId

    func backedUpInstallation() async throws -> CoinageInstallationId {
        installation
    }

    func subscribeAwaitingBackup() -> AnyAsyncSequence<Bool> {
        AsyncStream<Bool> { $0.finish() }.eraseToAnyAsyncSequence()
    }
}
