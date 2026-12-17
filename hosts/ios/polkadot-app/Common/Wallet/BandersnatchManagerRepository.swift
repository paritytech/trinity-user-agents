import Foundation
import KeyDerivation
import Individuality
import Products
import TrUAPIHost

/// Resolves personhood ring-VRF key managers under the stack's personhood id. Throws without a
/// stack.
protocol BandersnatchManagerRepositoryProtocol {
    func fullPerson() throws -> BandersnatchKeyManager
    func litePerson() throws -> BandersnatchKeyManager
}

extension BandersnatchManagerRepositoryProtocol {
    func keyResolver() throws -> BandersnatchKeyResolving {
        try BandersnatchKeyResolver(
            liteKeyManager: litePerson(),
            fullKeyManager: fullPerson()
        )
    }
}

struct BandersnatchManagerRepository: BandersnatchManagerRepositoryProtocol {
    private let stack: Stack?
    private let entropyManager: RootEntropyManaging

    init(
        stack: Stack?,
        entropyManager: RootEntropyManaging = RootEntropyManager.shared
    ) {
        self.stack = stack
        self.entropyManager = entropyManager
    }

    func fullPerson() throws -> BandersnatchKeyManager {
        try BandersnatchKeyManager.fullPerson(in: stack.orNotOpened(), entropyManager: entropyManager)
    }

    func litePerson() throws -> BandersnatchKeyManager {
        try BandersnatchKeyManager.litePerson(in: stack.orNotOpened(), entropyManager: entropyManager)
    }
}

extension BandersnatchManagerRepositoryProtocol where Self == BandersnatchManagerRepository {
    static var shared: BandersnatchManagerRepositoryProtocol {
        BandersnatchManagerRepository(stack: TrUAPIBundledStack.opened)
    }
}
