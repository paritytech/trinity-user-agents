import Foundation
@testable import polkadot_app
import Products

/// Reports a fixed TLD, or none.
struct StubDotNsTldProvider: DotNsTldProviding {
    let tld: String?

    func currentTld() -> String? { tld }
}
