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

        let firstRead = store.services()
        let secondRead = store.services()
        let forEachRuntime = store.launchServices()

        #expect(reads.count == 1)
        #expect([firstRead, secondRead] == [Self.expected, Self.expected])
        #expect(forEachRuntime == Self.services)
    }

    /// The app's launch gates wait for services, so a read that fails, or a service the app cannot call, has to come
    /// back as none rather than as a service the app would send requests to.
    @Test
    func servicesTheAppCannotUseAreNone() {
        var notAUrl = Self.services
        notAUrl.dub = ""
        let unusable = StackServicesStore(read: { notAUrl }, logger: StubLogger())
        let unreadable = StackServicesStore(read: { throw StackServicesUnavailable() }, logger: StubLogger())

        #expect([unusable.services(), unreadable.services()] == [nil, nil])
    }

    /// On a fresh install the app runs on the stack this build ships, which must name every service the app needs.
    @Test
    func aFreshInstallGetsEveryServiceTheAppNeeds() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }

        let services = try TrUAPIBundledStack.load().launchServices(databaseDirectory: directory.path)

        #expect(AppStackServices(services) != nil, "the bundled stack names \(services)")
    }
}

private extension StackServicesStoreTests {
    static let services = StackServices(
        dub: "https://dub.example/",
        turn: "https://turn.example/",
        ipfsGateway: "https://ipfs.example/ipfs/",
        dotnsContentResolver: Data(repeating: 0x11, count: 20),
        dotnsRegistry: Data(repeating: 0x10, count: 20),
        accountDataStore: Data(repeating: 0x12, count: 20),
        coinageInstance: 3
    )

    static let expected = AppStackServices(
        dubUrl: URL(string: "https://dub.example/")!,
        turnUrl: URL(string: "https://turn.example/")!,
        ipfsGatewayUrl: URL(string: "https://ipfs.example/ipfs/")!,
        dotNsContentResolver: Data(repeating: 0x11, count: 20),
        dotNsRegistry: Data(repeating: 0x10, count: 20),
        accountDataStore: Data(repeating: 0x12, count: 20),
        coinageInstanceId: 3
    )
}
