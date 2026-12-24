import Coinage
import Foundation
import Revive
import SubstrateSdk
import TrUAPIHost

/// The `AccountDataStore` contract of the stack the app read at launch, or nil when that stack names none.
final class AccountDataStoreConfigProvider: AccountDataStoreConfigProviding, @unchecked Sendable {
    private let services: StackServices?

    init(services: StackServices? = TrUAPIBundledStack.openedServices?.services) {
        self.services = services
    }

    func contractAddress() async -> EvmAddress? {
        services?.accountDataStore
    }
}
