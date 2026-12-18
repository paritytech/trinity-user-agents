import Foundation
import SubstrateSdk
import TrUAPIHost

protocol UsernameAttesterProviding {
    func attester() async throws -> AccountId
}

/// Gives the attester of the stack's DUB once the core's check passed, so the app does not sign a claim People
/// would refuse.
final class StackDubAttesterProvider: UsernameAttesterProviding {
    private let stackProvider: BundledStackProviderProtocol
    private let services: StackServicesProviding
    private let people: DubCheckHostBridge

    init(
        stackProvider: BundledStackProviderProtocol,
        services: StackServicesProviding,
        people: DubCheckHostBridge
    ) {
        self.stackProvider = stackProvider
        self.services = services
        self.people = people
    }

    func attester() async throws -> AccountId {
        guard let services = services.services() else {
            throw StackServicesUnavailable()
        }
        return try await stackProvider.bundledStack().checkDubForClaim(
            databaseDirectory: stackProvider.coreDatabaseDirectory(),
            services: services,
            people: people
        )
    }
}
