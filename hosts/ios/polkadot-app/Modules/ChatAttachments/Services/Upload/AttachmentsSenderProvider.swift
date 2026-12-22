import Foundation
import KeyDerivation
import TrUAPIHost

protocol AttachmentsSenderProviding {
    func getWallet() async throws -> WalletManaging
}

final class AttachmentsSenderProvider {
    let stack: Stack
    let entropyManager: RootEntropyManaging

    init(
        entropyManager: RootEntropyManaging = RootEntropyManager.shared,
        stack: Stack = TrUAPIBundledStack.stack
    ) {
        self.entropyManager = entropyManager
        self.stack = stack
    }
}

extension AttachmentsSenderProvider: AttachmentsSenderProviding {
    func getWallet() async throws -> WalletManaging {
        let path = try ChatKeyPaths.hop(stack: stack)
        return DynamicDerivedWallet(derivationPath: path, entropyManager: entropyManager)
    }
}
