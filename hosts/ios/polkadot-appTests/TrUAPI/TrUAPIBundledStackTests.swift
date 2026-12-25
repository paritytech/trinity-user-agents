import Foundation
import Testing

@testable import polkadot_app

/// The error from opening the bundled stack is logged where it leaves the device, so it names the
/// resource and never the path Foundation's own errors carry.
@Suite("Bundled stack loading")
struct TrUAPIBundledStackTests {
    @Test("an unreadable resource fails with its name only")
    func unreadableResourceFailsWithItsName() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(
            at: directory.appendingPathComponent("stack.build.json"),
            withIntermediateDirectories: true
        )
        defer { try? FileManager.default.removeItem(at: directory) }
        let bundle = try #require(Bundle(url: directory))

        #expect(throws: TrUAPIBundledStack.Error.unreadableResource(name: "stack.build.json")) {
            try TrUAPIBundledStack.load(from: bundle)
        }
    }

    /// The app finds its chains under the ids from the bundled build config, while `SupportedAssets` names its assets
    /// under `KnownChainId`. If the two disagreed, the app would look for its assets on chains it does not have.
    @Test("the chain ids by role are the ones the app's assets are kept under")
    func chainIdsByRoleMatchTheAssetChains() {
        #expect(
            [AppConfig.Chains.peopleChain, AppConfig.Chains.assethubChain]
                == [AppConfig.Assets.mainAsset.chainId, AppConfig.Assets.pgasAsset.chainId]
        )
    }
}
