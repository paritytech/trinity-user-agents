import Foundation
import TrUAPIHost

enum TestStack {
    /// Polkadot under the release build's config, read from the repository's `stacks/`.
    static let polkadot: Stack = {
        let stacks = URL(fileURLWithPath: "../../../../../../../stacks/", relativeTo: URL(fileURLWithPath: #filePath))
        let contents = { (name: String) in try! Data(contentsOf: stacks.appendingPathComponent(name)) }
        return try! Stack.openBundled(stack: BundledStack(
            config: contents("release.build.json"),
            descriptor: contents("polkadot.json")
        ))
    }()
}
