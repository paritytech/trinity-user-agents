import Foundation
import KeyDerivation

/// Resolves built-in account wallets. TLD-dependent accessors derive under the build's DotNs TLD;
/// TLD-independent accessors derive from fixed pallet-context paths and never fail.
protocol WalletManagerRepositoryProtocol {
    func main() throws -> WalletManaging
    func resourcesAlias() -> WalletManaging
    func internalPayout() -> WalletManaging
    func bulletInForChat() -> WalletManaging
}

struct WalletManagerRepository: WalletManagerRepositoryProtocol {
    private let tld: String

    init(tld: String) {
        self.tld = tld
    }

    func main() throws -> WalletManaging {
        try SelectedWallet.main(for: tld)
    }

    func resourcesAlias() -> WalletManaging {
        SelectedWallet.resourcesAlias()
    }

    func internalPayout() -> WalletManaging {
        SelectedWallet.internalPayout()
    }

    func bulletInForChat() -> WalletManaging {
        SelectedWallet.bulletInForChat()
    }
}

extension WalletManagerRepositoryProtocol where Self == WalletManagerRepository {
    static var shared: WalletManagerRepositoryProtocol {
        WalletManagerRepository(tld: TrUAPIBundledStack.tld)
    }
}
