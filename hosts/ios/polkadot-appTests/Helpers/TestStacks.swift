import Foundation
import TrUAPIHost
@testable import polkadot_app

/// Stacks from the repository's `stacks/` for tests that need one other than
/// the stack their build runs. The test target's "Bundle Trinity test stacks"
/// build phase copies them into the test bundle, so they stay as current as the
/// copies the app builds ship.
enum TestStacks {
    /// paseo-next-v2, under the nightly build's config.
    static func paseoNextV2() throws -> Stack {
        try Stack.openBundled(stack: BundledStack(
            config: contents(of: "nightly.build"),
            descriptor: contents(of: "paseo-next-v2")
        ))
    }

    /// Polkadot, under the release build's config.
    static func polkadot() throws -> Stack {
        try Stack.openBundled(stack: BundledStack(
            config: contents(of: "release.build"),
            descriptor: contents(of: "polkadot")
        ))
    }
}

private extension TestStacks {
    static func contents(of resource: String) throws -> Data {
        guard let url = Bundle(for: BundleToken.self).url(forResource: resource, withExtension: "json") else {
            throw TrUAPIBundledStack.Error.missingResource(name: "\(resource).json")
        }
        return try Data(contentsOf: url)
    }
}

private final class BundleToken {}
