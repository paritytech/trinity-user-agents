import Foundation
import Operation_iOS
import StructuredConcurrency
import Testing
import ChainRegistry
import SubstrateSdk
import TrUAPIHost

@testable import polkadot_app

@Suite(.timeLimit(.minutes(1)))
struct StackChainsSourceTests {
    /// The wallet has to reach a stack chain on the nodes the core runs it on, or the two would show different
    /// chains. The app's entry keeps how the chain looks, and a chain outside the stack stays as Remote Config has it.
    @Test
    func aStackChainTakesItsNodesAndGenesisFromTheStack() async throws {
        let people = ChainMock.makeRemoteChain(id: "release-people", name: "People")
        let hydration = ChainMock.makeRemoteChain(id: "hydration", name: "Hydration")
        let remoteConfig = Self.remoteConfig(listing: [people, hydration])
        let chainCaches = RecordingChainCaches()
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople], chainCaches: chainCaches)

        let chains = try await source.asyncWaitChains().asyncExecute()

        let stackPeople = RemoteChainModel(
            chainId: "release-people",
            parentId: nil,
            name: "People",
            assets: people.assets,
            nodes: [RemoteChainNodeModel(url: Self.stackNode, name: Self.stackNode, features: nil)],
            nodeSelectionStrategy: nil,
            addressPrefix: people.addressPrefix,
            genesisHash: Self.stackPeople.genesisHash.toHex(),
            types: nil,
            icon: nil,
            options: nil,
            externalApi: nil,
            explorers: nil,
            additional: nil
        )
        #expect(chains == [stackPeople, hydration])
        #expect(chainCaches.droppedFor == [[Self.stackPeople]])
    }

    /// An app that cannot read its stack services still syncs the chains Remote Config lists. It hands the caches no
    /// stack chains, so the next run with services counts every stack chain as moved.
    @Test
    func withoutStackServicesTheListStaysAsRemoteConfigHasIt() async throws {
        let people = ChainMock.makeRemoteChain(id: "release-people", name: "People")
        let remoteConfig = Self.remoteConfig(listing: [people])
        let chainCaches = RecordingChainCaches()
        let source = Self.source(remoteConfig: remoteConfig, stackChains: nil, chainCaches: chainCaches)

        let chains = try await source.asyncWaitChains().asyncExecute()

        #expect(chains == [people])
        #expect(chainCaches.droppedFor == [[]])
    }

    /// When the read fails the sync keeps the chains it has, which still match their caches, so nothing is dropped.
    @Test
    func aListThatCannotBeReadDropsNoCache() async throws {
        let remoteConfig = Self.remoteConfig(listing: [])
        remoteConfig.errorToThrow = BaseOperationError.unexpectedDependentResult
        let chainCaches = RecordingChainCaches()
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople], chainCaches: chainCaches)

        await #expect(throws: BaseOperationError.unexpectedDependentResult) {
            try await source.asyncWaitChains().asyncExecute()
        }
        #expect(chainCaches.droppedFor == [])
    }

    /// A config that is not UTF-8 cannot be handed to the core, so the read fails before any cache is dropped and the
    /// sync keeps the chains it has.
    @Test
    func aConfigThatIsNotUtf8FailsTheRead() async throws {
        let remoteConfig = Self.remoteConfig(listing: [])
        remoteConfig.chainConfigToReturn = Data([0xFF, 0xFE])
        let chainCaches = RecordingChainCaches()
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople], chainCaches: chainCaches)

        await #expect(throws: StackChainsSourceError.configNotUtf8) {
            try await source.asyncWaitChains().asyncExecute()
        }
        #expect(chainCaches.droppedFor == [])
    }

    /// Saving a moved chain over caches that are still there would let the wallet read the old chain's data under its
    /// id. A failed drop fails the read instead, so the sync keeps the chains it has and the next sync drops again.
    @Test
    func aFailedCacheDropFailsTheRead() async throws {
        let remoteConfig = Self.remoteConfig(listing: [ChainMock.makeRemoteChain(id: "release-people", name: "People")])
        let chainCaches = RecordingChainCaches()
        chainCaches.failure = BaseOperationError.unexpectedDependentResult
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople], chainCaches: chainCaches)

        await #expect(throws: BaseOperationError.unexpectedDependentResult) {
            try await source.asyncWaitChains().asyncExecute()
        }
    }
}

private extension StackChainsSourceTests {
    static let stackNode = "wss://people.stack.example"

    static let stackPeople = HostChain(
        role: "People",
        chainId: "release-people",
        genesisHash: Data(repeating: 0xAB, count: 32),
        rpc: [stackNode],
        cacheKey: "0x4d43:1:abab"
    )

    static func remoteConfig(listing chains: [RemoteChainModel]) -> MockRemoteConfigManager {
        let remoteConfig = MockRemoteConfigManager()
        remoteConfig.chainsToReturn = chains
        return remoteConfig
    }

    /// The source holds `remoteConfig` unowned, so the test keeps it.
    static func source(
        remoteConfig: MockRemoteConfigManager,
        stackChains: [HostChain]?,
        chainCaches: RecordingChainCaches
    ) -> StackChainsSource {
        let services = stackChains.map { chains in
            var services = StackServices.stub
            services.chains = chains
            return services
        }
        return StackChainsSource(
            remoteConfig: remoteConfig,
            stackServices: StubStackServices(services),
            databaseDirectory: { FileManager.default.temporaryDirectory.path },
            chainCaches: chainCaches,
            operationQueue: OperationManagerFacade.sharedDefaultQueue
        )
    }
}

private final class RecordingChainCaches: StackChainCachesDropping {
    private(set) var droppedFor: [[HostChain]] = []
    var failure: Error?

    func dropCaches(ofChainsIn chains: [HostChain]) -> CompoundOperationWrapper<Void> {
        droppedFor.append(chains)
        if let failure {
            return .createWithError(failure)
        }
        return .createWithResult(())
    }
}
