import Foundation
import Individuality
import KeyDerivation
import TrUAPIHost

/// Built-in account wallets. Stack-dependent accounts (`main`) derive under the stack's
/// personhood id and must be resolved through `WalletManagerRepositoryProtocol`; the
/// stack-independent accounts use fixed pallet-context paths.
enum SelectedWallet {
    static func main(in stack: Stack) -> DynamicDerivedWallet {
        DynamicDerivedWallet(derivationPath: WalletDerivationPath.main(in: stack))
    }

    static func resourcesAlias() -> DynamicDerivedWallet {
        DynamicDerivedWallet(derivationPath: "//\(PalletContext.resources)")
    }

    static func internalPayout() -> DynamicDerivedWallet {
        DynamicDerivedWallet(derivationPath: "//\(PalletContext.privacyVoucher)")
    }

    static func bulletInForChat() -> DynamicDerivedWallet {
        DynamicDerivedWallet(derivationPath: WalletDerivationPath.bulletInForChat)
    }
}
