import Foundation
import SubstrateSdk
import TrUAPIHost

protocol UsernameAttesterProviding {
    func attester() async throws -> AccountId
}

/// Gives the attester of the stack's DUB once the core's check passed, so the app does not sign a claim People
/// would refuse.
final class StackDubAttesterProvider: UsernameAttesterProviding {
    private let stack: () throws -> BundledStack
    private let databaseDirectory: () throws -> String
    private let services: StackServicesProviding
    private let people: DubCheckHostBridge

    init(
        stack: @escaping () throws -> BundledStack,
        databaseDirectory: @escaping () throws -> String,
        services: StackServicesProviding,
        people: DubCheckHostBridge
    ) {
        self.stack = stack
        self.databaseDirectory = databaseDirectory
        self.services = services
        self.people = people
    }

    func attester() async throws -> AccountId {
        guard let services = services.services() else {
            throw StackServicesUnavailable()
        }
        return try await stack().checkDubForClaim(
            databaseDirectory: databaseDirectory(),
            services: services,
            people: people
        )
    }
}
