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

    /// A build of a stack nobody wrote chain facts for runs without them. One whose facts are there but cannot be read
    /// is broken, and says so.
    @Test("a build without chain facts has none, and unreadable ones fail with their name only")
    func chainFactsAreOptional() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }

        let withoutFacts = try #require(Bundle(url: directory))
        #expect(try TrUAPIBundledStack.chainFacts(from: withoutFacts) == nil)

        let nested = directory.appendingPathComponent("unreadable")
        try FileManager.default.createDirectory(
            at: nested.appendingPathComponent("stack.chain-facts.json"),
            withIntermediateDirectories: true
        )
        let unreadable = try #require(Bundle(url: nested))
        #expect(throws: TrUAPIBundledStack.Error.unreadableResource(name: "stack.chain-facts.json")) {
            try TrUAPIBundledStack.chainFacts(from: unreadable)
        }
    }

    /// Without the facts of its own stack, a new install has no payment asset until the core has read the chains.
    @Test("the app ships the chain facts of the stack it runs")
    func shippedChainFactsNameTheMainAsset() throws {
        let services = try TrUAPIBundledStack.load().launchServices(databaseDirectory: nil)
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }

        let facts = try services.chainFacts(
            databaseDirectory: directory.path,
            bundled: TrUAPIBundledStack.chainFacts()
        )

        let mainAsset = AppConfig.Assets.mainAsset
        #expect(facts[mainAsset.chainId]?.paymentAsset.map { UInt64($0.assetId) } == mainAsset.assetId)
    }

    /// The app looks its chains up by role. A role that the stack spells otherwise would leave the app without that
    /// chain.
    @Test("the bundled stack has every chain the app looks up")
    func bundledStackHasTheChainsTheAppLooksUp() throws {
        let services = try TrUAPIBundledStack.load().launchServices(databaseDirectory: nil)
        let lookedUp: Set = [
            AppConfig.Chains.relayChain,
            AppConfig.Chains.peopleChain,
            AppConfig.Chains.bulletInChain,
            AppConfig.Chains.assethubChain
        ]

        #expect(lookedUp.subtracting(services.chains.map(\.role)) == [])
    }
}
