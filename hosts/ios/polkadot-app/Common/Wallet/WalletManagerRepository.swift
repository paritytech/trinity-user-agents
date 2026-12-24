import Foundation
import KeyDerivation
import Products
import TrUAPIHost

/// Resolves built-in account wallets. Stack-dependent accessors derive under the stack's
/// personhood id and throw without a stack; stack-independent accessors derive from fixed
/// pallet-context paths and never fail.
protocol WalletManagerRepositoryProtocol {
    func main() throws -> WalletManaging
    func resourcesAlias() -> WalletManaging
    func internalPayout() -> WalletManaging
    func bulletInForChat() -> WalletManaging
}

struct WalletManagerRepository: WalletManagerRepositoryProtocol {
    private let stack: Stack?

    init(stack: Stack?) {
        self.stack = stack
    }

    func main() throws -> WalletManaging {
        try SelectedWallet.main(in: stack.orNotOpened())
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
        WalletManagerRepository(stack: TrUAPIBundledStack.opened)
    }
}
