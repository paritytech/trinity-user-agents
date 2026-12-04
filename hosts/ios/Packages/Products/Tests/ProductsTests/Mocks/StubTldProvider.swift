import Foundation
@testable import Products

/// Serves a fixed TLD so name canonicalisation is deterministic.
struct StubTldProvider: DotNsTldProviding {
    var tld: String = "dot"

    func currentTld() -> String? { tld }
}

/// Stands in for a build whose stack could not be opened, so it has no TLD.
struct FailingTldProvider: DotNsTldProviding {
    func currentTld() -> String? { nil }
}
