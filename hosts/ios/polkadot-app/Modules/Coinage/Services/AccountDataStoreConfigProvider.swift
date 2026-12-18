import Coinage
import Foundation
import Revive
import SubstrateSdk
import TrUAPIHost

/// The `AccountDataStore` contract of the stack the app read at launch, or nil when that stack names none.
final class AccountDataStoreConfigProvider: AccountDataStoreConfigProviding, @unchecked Sendable {
    private let stackServices: StackServicesStoreProtocol

    init(stackServices: StackServicesStoreProtocol = StackServicesStore.shared) {
        self.stackServices = stackServices
    }

    func contractAddress() async -> EvmAddress? {
        stackServices.services()?.accountDataStore
    }
}
