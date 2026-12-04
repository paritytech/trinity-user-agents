import Coinage
import Foundation
import Testing
import TrUAPIHost

@testable import polkadot_app

struct StackServicesStoreTests {
    /// The app reads the copy its core will start from, so both call the same stack. Features such as Coinage capture
    /// what they read when they start, so the store reads once and keeps it for the run.
    @Test
    func theStoredCopyIsReadOncePerRun() {
        let reads = CallCounter()
        let store = StackServicesStore(
            readAtLaunch: {
                reads.increment()
                return Self.stored
            },
            readBundled: { Self.bundled },
            logger: StubLogger()
        )

        let firstRead = store.services()
        let secondRead = store.services()

        #expect(reads.count == 1)
        #expect([firstRead, secondRead] == [Self.storedServices, Self.storedServices])
    }

    /// Only a running core fetches a copy that replaces the stored one, and the app builds its core only once it has
    /// services, so a stored copy without one must not keep the app on its launch screen for good. Only what it lacks
    /// comes from the bundled copy, so the app's contracts stay those of the chains the core runs.
    @Test
    func aServiceTheStoredCopyLacksComesFromTheBundledOne() {
        var stored = Self.stored
        stored.turn = []
        let store = Self.store(stored: stored)

        #expect(store.services() == Self.storedServices.with(turnUrl: Self.bundledServices.turnUrl))
    }

    /// A registry and a content resolver of different dotNS deployments would resolve names against each other.
    @Test
    func aMissingContentResolverTakesBothDotNsContractsFromTheBundledCopy() {
        var stored = Self.stored
        stored.dotnsContentResolver = nil
        let store = Self.store(stored: stored)

        #expect(
            store.services() == Self.storedServices.with(
                dotNsContentResolver: Self.bundledServices.dotNsContentResolver,
                dotNsRegistry: Self.bundledServices.dotNsRegistry
            )
        )
    }

    /// Coinage keeps the instance it read for the run, so the app needs one even when the stored copy names none.
    @Test
    func aMissingCoinageInstanceComesFromTheBundledCopy() {
        var stored = Self.stored
        stored.coinageInstance = nil
        let store = Self.store(stored: stored)

        #expect(store.services() == Self.storedServices.with(coinageInstanceId: Self.bundledServices.coinageInstanceId))
    }

    /// The app runs without a registry or an `AccountDataStore` contract, as the core does, so the bundled copy's
    /// must not stand in for them, even when it fills in a service.
    @Test
    func optionalContractsTheStoredCopyLacksStayUnset() {
        var stored = Self.stored
        stored.turn = []
        stored.dotnsRegistry = nil
        stored.accountDataStore = nil
        let store = Self.store(stored: stored)

        #expect(
            store.services() == Self.storedServices.with(
                turnUrl: Self.bundledServices.turnUrl,
                dotNsRegistry: .some(nil),
                accountDataStore: .some(nil)
            )
        )
    }

    /// A core database that does not open, as after installing an older build over a newer one, stops only the
    /// core, as it always has. The app's own features still start on the bundled copy.
    @Test
    func aDatabaseThatDoesNotOpenRunsTheBundledCopy() {
        let store = StackServicesStore(
            readAtLaunch: { throw StackServicesUnavailable() },
            readBundled: { Self.bundled },
            logger: StubLogger()
        )

        #expect(store.services() == Self.bundledServices)
    }

    @Test
    func withoutAUsableCopyTheAppHasNoServices() {
        var stored = Self.stored
        stored.dub = []
        let lacking = StackServicesStore(
            readAtLaunch: { stored },
            readBundled: { throw StackServicesUnavailable() },
            logger: StubLogger()
        )
        let unreadable = StackServicesStore(
            readAtLaunch: { throw StackServicesUnavailable() },
            readBundled: { throw StackServicesUnavailable() },
            logger: StubLogger()
        )

        #expect([lacking.services(), unreadable.services()] == [nil, nil])
    }

    /// The app keeps its services for the run, so once the core runs a copy that names other values for the app, such
    /// as one a rebuilt runtime started from, only a restart brings the two back together. A copy that differs only in
    /// what the app does not use, such as a second gateway, or in a service the app filled in with the same value,
    /// needs no restart.
    @Test
    func theAppRunsTheCoresServicesUntilTheCoreTakesOthers() {
        var lackingTurn = Self.stored
        lackingTurn.turn = []
        var withTheBundledTurn = Self.stored
        withTheBundledTurn.turn = Self.bundled.turn
        var withASecondGateway = Self.stored
        withASecondGateway.ipfsGateway.append("https://ipfs.second.example/ipfs/")
        var moved = Self.stored
        moved.dub = ["https://dub.moved.example/"]
        let started = Self.store(stored: Self.stored)
        let filled = Self.store(stored: lackingTurn)
        let onTheBundledCopy = StackServicesStore(
            readAtLaunch: { throw StackServicesUnavailable() },
            readBundled: { Self.bundled },
            logger: StubLogger()
        )
        _ = [started, filled, onTheBundledCopy].map { $0.services() }

        #expect(
            [
                started.runs(Self.stored),
                started.runs(withASecondGateway),
                started.runs(moved),
                filled.runs(lackingTurn),
                filled.runs(withTheBundledTurn),
                filled.runs(Self.stored),
                onTheBundledCopy.runs(Self.bundled),
                onTheBundledCopy.runs(Self.stored)
            ] == [true, true, false, true, true, false, true, false]
        )
    }

    /// The core reports its first status from its own thread while the app may still be reading its services, so
    /// that report must not start a second read. The app then reads the copy the core stored by then.
    @Test
    func beforeTheAppReadsItsServicesItRunsTheCores() {
        let reads = CallCounter()
        let store = StackServicesStore(
            readAtLaunch: {
                reads.increment()
                return Self.stored
            },
            readBundled: { Self.bundled },
            logger: StubLogger()
        )

        #expect(store.runs(Self.bundled))
        #expect(reads.count == 0)
    }

    /// The fallback is only a way out if the stack this build ships names every service the app needs.
    @Test
    func theStackThisBuildShipsNamesEveryServiceTheAppNeeds() throws {
        let bundled = try TrUAPIBundledStack.load().bundledStatus().services()

        #expect(AppStackServices(bundled) != nil, "the bundled stack names \(bundled)")
    }
}

private extension StackServicesStoreTests {
    static let stored = services(named: "stored", addressByte: 0x10, coinageInstance: 3)
    static let bundled = services(named: "bundled", addressByte: 0x20, coinageInstance: 4)
    static let storedServices = expected(named: "stored", addressByte: 0x10, coinageInstance: 3)
    static let bundledServices = expected(named: "bundled", addressByte: 0x20, coinageInstance: 4)

    static func store(stored: StackServices) -> StackServicesStore {
        StackServicesStore(readAtLaunch: { stored }, readBundled: { Self.bundled }, logger: StubLogger())
    }

    static func services(named name: String, addressByte: UInt8, coinageInstance: UInt32) -> StackServices {
        StackServices(
            dub: ["https://dub.\(name).example/"],
            turn: ["https://turn.\(name).example/"],
            ipfsGateway: ["https://ipfs.\(name).example/ipfs/"],
            dotnsRegistry: Data(repeating: addressByte, count: 20),
            dotnsContentResolver: Data(repeating: addressByte + 1, count: 20),
            accountDataStore: Data(repeating: addressByte + 2, count: 20),
            coinageInstance: coinageInstance
        )
    }

    static func expected(named name: String, addressByte: UInt8, coinageInstance: UInt32) -> AppStackServices {
        AppStackServices(
            dubUrl: URL(string: "https://dub.\(name).example/")!,
            turnUrl: URL(string: "https://turn.\(name).example/")!,
            ipfsGatewayUrl: URL(string: "https://ipfs.\(name).example/ipfs/")!,
            dotNsContentResolver: Data(repeating: addressByte + 1, count: 20),
            dotNsRegistry: Data(repeating: addressByte, count: 20),
            accountDataStore: Data(repeating: addressByte + 2, count: 20),
            coinageInstanceId: coinageInstance
        )
    }
}

private extension AppStackServices {
    /// A copy with the given fields replaced. An optional contract is cleared with `.some(nil)`.
    func with(
        turnUrl: URL? = nil,
        dotNsContentResolver: Data? = nil,
        dotNsRegistry: Data?? = .none,
        accountDataStore: Data?? = .none,
        coinageInstanceId: CoinageInstanceId? = nil
    ) -> AppStackServices {
        AppStackServices(
            dubUrl: dubUrl,
            turnUrl: turnUrl ?? self.turnUrl,
            ipfsGatewayUrl: ipfsGatewayUrl,
            dotNsContentResolver: dotNsContentResolver ?? self.dotNsContentResolver,
            dotNsRegistry: dotNsRegistry ?? self.dotNsRegistry,
            accountDataStore: accountDataStore ?? self.accountDataStore,
            coinageInstanceId: coinageInstanceId ?? self.coinageInstanceId
        )
    }
}
