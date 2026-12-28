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

    /// Without chain facts a new install has no payment asset, so its main screen opens without Chats and Wallet. A
    /// build that lost them has to fail before that screen opens.
    @Test("a build without chain facts fails with their name")
    func missingChainFactsFailWithTheirName() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let bundle = try #require(Bundle(url: directory))

        #expect(throws: TrUAPIBundledStack.Error.missingResource(name: "stack.chain-facts.json")) {
            try TrUAPIBundledStack.chainFacts(from: bundle)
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
            bundled: TrUAPIBundledStack.loadedChainFacts.get()
        )

        let mainAsset = AppConfig.Assets.mainAsset
        #expect(facts[mainAsset.chainId]?.paymentAsset.map { UInt64($0.assetId) } == mainAsset.assetId)
    }

    @Test("the app runs the picked stack once it opens in that stack's own directory")
    func pickedStack() throws {
        let bundled = try TrUAPIBundledStack.load()
        let link = makeStackLink()
        let storage = try bundled.importing(link).storage()
        defer { try? FileManager.default.removeItem(at: storage.applicationSupportDirectory) }

        var launched: [String?] = []
        let running = TrUAPIBundledStack.stackToRun(
            importedFrom: link,
            in: bundled,
            launchServices: { stack, directory in
                launched = [stack.imported, directory]
                return try bundled.launchServices(databaseDirectory: nil)
            },
            logger: StubLogger()
        )

        #expect(running.imported == link)
        #expect(try launched == [link, TrUAPIHostRuntimeProvider.coreDatabaseDirectory(stack: storage)])
    }

    /// Without the fallback, a picked stack whose stored copy is gone or too old would stop every launch.
    @Test("the app runs its own stack when the picked one does not open", arguments: [
        makeStackLink(),
        "not a stack link"
    ])
    func pickedStackThatDoesNotOpen(link: String) throws {
        let bundled = try TrUAPIBundledStack.load()
        defer {
            if let storage = try? bundled.importing(link).storage() {
                try? FileManager.default.removeItem(at: storage.applicationSupportDirectory)
            }
        }

        let running = TrUAPIBundledStack.stackToRun(importedFrom: link, in: bundled, logger: StubLogger())

        #expect(running.imported == nil)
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
