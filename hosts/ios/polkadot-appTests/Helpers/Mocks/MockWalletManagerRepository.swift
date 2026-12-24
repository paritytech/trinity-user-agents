import Foundation
@testable import polkadot_app
import KeyDerivation
import Keystore_iOS
import Individuality
import SubstrateSdk
import TrUAPIHost

/// Derives real wallets over an in-memory entropy manager under a stack, so consumer tests get
/// deterministic `WalletManaging` instances without touching the keychain or the DotNs chain.
final class MockWalletManagerRepository: WalletManagerRepositoryProtocol {
    let stack: Stack
    let entropyManager: RootEntropyManaging

    init(stack: Stack, entropyManager: RootEntropyManaging) {
        self.stack = stack
        self.entropyManager = entropyManager
    }

    convenience init(entropyManager: RootEntropyManaging) throws {
        try self.init(stack: TestStacks.paseoNextV2(), entropyManager: entropyManager)
    }

    convenience init() throws {
        let manager = RootEntropyManager(
            keychain: InMemoryKeychain(),
            installationKeyIdStore: MockInstallationKeyIdStore()
        )
        try manager.createRootEntropy(Data.randomOrError(of: 32))
        try self.init(entropyManager: manager)
    }

    func main() -> WalletManaging { wallet(WalletDerivationPath.main(in: stack)) }
    func resourcesAlias() -> WalletManaging { wallet("//\(PalletContext.resources)") }
    func internalPayout() -> WalletManaging { wallet("//\(PalletContext.privacyVoucher)") }
    func bulletInForChat() -> WalletManaging { wallet(WalletDerivationPath.bulletInForChat) }

    private func wallet(_ derivationPath: String) -> WalletManaging {
        DynamicDerivedWallet(derivationPath: derivationPath, entropyManager: entropyManager)
    }
}
