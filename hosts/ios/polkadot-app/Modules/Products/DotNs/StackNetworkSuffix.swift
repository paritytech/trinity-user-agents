import Foundation
import Individuality
import TrUAPIHost

/// The network suffix that personhood proof contexts are built from, as the stack names it.
struct StackNetworkSuffix: NetworkSuffixProviding {
    let stack: Stack

    func networkSuffix() async throws -> Data {
        stack.networkSuffix()
    }
}
