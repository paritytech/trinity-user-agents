import Foundation
import Individuality

/// The stack's TLD as the network suffix that personhood proof contexts are built from.
struct StackNetworkSuffix: NetworkSuffixProviding {
    let tld: String

    func networkSuffix() async throws -> Data {
        Data(tld.utf8)
    }
}
