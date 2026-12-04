import Foundation
import Individuality

public enum DotNsTldError: Error {
    case unavailable
}

/// The dotNS TLD of the stack the build runs, without the leading dot. The core refuses any copy of the stack that
/// changes it, so it stays the same for as long as the build is installed.
public protocol DotNsTldProviding: NetworkSuffixProviding {
    /// `nil` only when the build's stack could not be opened.
    func currentTld() -> String?
}

public extension DotNsTldProviding {
    func currentTldOrError() throws -> String {
        guard let tld = currentTld() else { throw DotNsTldError.unavailable }
        return tld
    }

    func networkSuffix() async throws -> Data {
        try Data(currentTldOrError().utf8)
    }
}
