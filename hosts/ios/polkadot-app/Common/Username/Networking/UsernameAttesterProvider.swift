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
    private let services: StackServices
    private let people: DubCheckHostBridge

    init(
        stackProvider: BundledStackProviderProtocol,
        services: StackServices,
        people: DubCheckHostBridge
    ) {
        self.stackProvider = stackProvider
        self.services = services
        self.people = people
    }

    func attester() async throws -> AccountId {
        try await stackProvider.bundledStack().checkDubForClaim(
            databaseDirectory: stackProvider.coreDatabaseDirectory(),
            services: services,
            people: people
        )
    }
}
