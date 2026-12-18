import Foundation
import SubstrateSdk
import TrUAPIHost

protocol UsernameAttesterProviderProtocol {
    func attester() async throws -> AccountId
}

/// Gives the attester of the stack's DUB once the core's check passed, so the app does not sign a claim People
/// would refuse.
final class StackDubAttesterProvider: UsernameAttesterProviderProtocol {
    private let stackProvider: BundledStackProviderProtocol
    private let services: StackServicesStoreProtocol
    private let people: DubCheckHostBridge

    init(
        stackProvider: BundledStackProviderProtocol,
        services: StackServicesStoreProtocol,
        people: DubCheckHostBridge
    ) {
        self.stackProvider = stackProvider
        self.services = services
        self.people = people
    }

    func attester() async throws -> AccountId {
        guard let services = services.services() else {
            throw StackServicesError.unavailable
        }
        return try await stackProvider.bundledStack().checkDubForClaim(
            databaseDirectory: stackProvider.coreDatabaseDirectory(),
            services: services,
            people: people
        )
    }
}
