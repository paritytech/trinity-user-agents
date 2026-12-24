import Foundation
import KeyDerivation
import TrUAPIHost

/// Derivation paths of the built-in accounts. Product-account paths carry the 32-byte
/// index as a hex segment — always build them via `ProductDerivationPath`, never hand-format.
enum WalletDerivationPath {
    /// Main account (RFC-0028): `//product//{stack personhood id}/{index_bytes(0)}`.
    static func main(in stack: Stack) -> String {
        ProductDerivationPath.productAccount(
            productId: stack.personhoodProductId(),
            index: DerivationIndex32(index: 0)
        )
    }

    static var bulletInForChat: String { "//allowance//bulletin//chat" }
}
