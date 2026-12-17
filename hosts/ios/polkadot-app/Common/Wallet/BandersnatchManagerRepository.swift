import Foundation
import KeyDerivation
import Individuality

/// Resolves personhood ring-VRF key managers against the build's DotNs TLD.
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
    private let tld: String
    private let entropyManager: RootEntropyManaging

    init(
        tld: String,
        entropyManager: RootEntropyManaging = RootEntropyManager.shared
    ) {
        self.tld = tld
        self.entropyManager = entropyManager
    }

    func fullPerson() throws -> BandersnatchKeyManager {
        try BandersnatchKeyManager.fullPerson(
            for: tld,
            entropyManager: entropyManager
        )
    }

    func litePerson() throws -> BandersnatchKeyManager {
        try BandersnatchKeyManager.litePerson(
            for: tld,
            entropyManager: entropyManager
        )
    }
}

extension BandersnatchManagerRepositoryProtocol where Self == BandersnatchManagerRepository {
    static var shared: BandersnatchManagerRepositoryProtocol {
        BandersnatchManagerRepository(tld: TrUAPIBundledStack.tld)
    }
}
