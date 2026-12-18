import Foundation
import ChainStore
import SubstrateSdk
import StructuredConcurrency

public enum ConsumerRegistrationFormat: Sendable {
    /// `(account, verifier, identifier_key, username_base, reserved_username)`
    case withUsername
    /// `(account, verifier, identifier_key)`
    case accountOnly
}

public protocol ConsumerRegistrationFormatProviding: Sendable {
    func fetchFormat() async throws -> ConsumerRegistrationFormat
}

/// Runtimes drop `UsernameOwnerOf` together with the username part of the registration message,
/// so its presence tells which message the runtime expects.
public final class ConsumerRegistrationFormatProvider: @unchecked Sendable {
    private let peopleChainId: ChainId
    private let chainRegistry: ChainResourceProtocol

    public init(peopleChainId: ChainId, chainRegistry: ChainResourceProtocol) {
        self.peopleChainId = peopleChainId
        self.chainRegistry = chainRegistry
    }
}

extension ConsumerRegistrationFormatProvider: ConsumerRegistrationFormatProviding {
    public func fetchFormat() async throws -> ConsumerRegistrationFormat {
        let runtimeProvider = try chainRegistry.getRuntimeCodingServiceOrError(for: peopleChainId)
        let codingFactory = try await runtimeProvider.fetchCoderFactoryOperation().asyncExecute()

        return codingFactory.hasStorage(for: ResourcesPallet.usernameOwnerOf) ? .withUsername : .accountOnly
    }
}
