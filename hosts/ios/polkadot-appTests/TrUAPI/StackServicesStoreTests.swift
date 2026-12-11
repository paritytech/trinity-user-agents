import Foundation
import Testing
import TrUAPIHost

@testable import polkadot_app

struct StackServicesStoreTests {
    /// The app reads the copy its core will start from, so both call the same stack. Features such as Coinage capture
    /// what they read when they start, so the store reads once and keeps it for the run, and each runtime checks its
    /// copy against that same read.
    @Test
    func theServicesAreReadOncePerRun() {
        let reads = CallCounter()
        let store = StackServicesStore(
            read: {
                reads.increment()
                return Self.services
            },
            logger: StubLogger()
        )

        #expect([store.services(), store.services()] == [Self.services, Self.services])
        #expect(reads.count == 1)
    }

    /// A failed read stops setup on the services screen, which has no Try Again because another read in the same
    /// launch reads the same stack. The store keeps the failure for the run.
    @Test
    func aFailedReadGivesNoServicesForTheRun() {
        let reads = CallCounter()
        let unreadable = StackServicesStore(
            read: {
                reads.increment()
                throw StackServicesUnavailable()
            },
            logger: StubLogger()
        )

        #expect([unreadable.services(), unreadable.services()] == [nil, nil])
        #expect(reads.count == 1)
    }

    /// On a fresh install the app runs on the stack this build ships, which must name every service the app needs.
    @Test
    func aFreshInstallGetsEveryServiceTheAppNeeds() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }

        let services = try TrUAPIBundledStack.load().launchServices(databaseDirectory: directory.path)

        // The URL accessors trap on a URL Foundation cannot read.
        let urls = [services.dub, services.turn, services.ipfsGateway].map { URL(string: $0) }
        #expect(!urls.contains(nil), "the bundled stack names \(services)")
    }
}

private extension StackServicesStoreTests {
    static let services = StackServices(
        chains: [],
        hopNodes: [],
        dub: "https://dub.example/",
        turn: "https://turn.example/",
        ipfsGateway: "https://ipfs.example/ipfs/",
        dotnsContentResolver: Data(repeating: 0x11, count: 20),
        dotnsRegistry: Data(repeating: 0x10, count: 20),
        accountDataStore: Data(repeating: 0x12, count: 20),
        coinageInstance: 3,
        paymentAsset: nil
    )
}
