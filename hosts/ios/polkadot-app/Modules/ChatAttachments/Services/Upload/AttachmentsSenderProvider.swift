import Foundation
import KeyDerivation

protocol AttachmentsSenderProviding {
    func getWallet() async throws -> WalletManaging
}

final class AttachmentsSenderProvider {
    let tld: String
    let entropyManager: RootEntropyManaging

    init(
        entropyManager: RootEntropyManaging = RootEntropyManager.shared,
        tld: String = TrUAPIBundledStack.tld
    ) {
        self.entropyManager = entropyManager
        self.tld = tld
    }
}

extension AttachmentsSenderProvider: AttachmentsSenderProviding {
    func getWallet() async throws -> WalletManaging {
        let path = try ChatKeyPaths.hop(tld: tld)
        return DynamicDerivedWallet(derivationPath: path, entropyManager: entropyManager)
    }
}
