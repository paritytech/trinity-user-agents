import Foundation

@testable import polkadot_app

extension StackStorage {
    static let imported = StackStorage(name: "stack-0123456789abcdef0123456789abcdef")
    static let otherImported = StackStorage(name: "stack-fedcba9876543210fedcba9876543210")
}

/// Names a stack no other test uses, since every imported stack has a directory of its own.
func makeStackLink() -> String {
    "polkadotapp://stack?url=https%3A%2F%2F\(UUID().uuidString.lowercased()).example%2Fstack.json"
}

/// Links of one signed stack at two addresses, which no other test uses.
func makeMovedStackLinks() throws -> (old: String, new: String) {
    let key = try Data.randomOrError(of: 32).toHex(includePrefix: true)
    return ("\(makeStackLink())&key=\(key)", "\(makeStackLink())&key=\(key)")
}
