import Combine
import Individuality
import SubstrateSdk

@testable import polkadot_app

/// Every account has `name` on the chain, or none when it is `nil`.
struct StubIdentityService: IdentityServiceProtocol {
    let name: Username?

    func subscribe(to accountId: AccountId) -> AnyPublisher<Username?, Error> {
        username(for: accountId)
    }

    func username(for _: AccountId) -> AnyPublisher<Username?, Error> {
        Just(name).setFailureType(to: Error.self).eraseToAnyPublisher()
    }
}
