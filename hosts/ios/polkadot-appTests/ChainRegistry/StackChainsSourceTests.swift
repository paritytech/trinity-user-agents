import Foundation
import Testing
import ChainRegistry
import SubstrateSdk
import TrUAPIHost

@testable import polkadot_app

@Suite(.timeLimit(.minutes(1)))
struct StackChainsSourceTests {
    /// The wallet has to reach a stack chain on the nodes the core runs it on, or the two would show different
    /// chains. The app's entry only says how the chain looks. A chain the stack does not have is not listed, whatever
    /// Remote Config holds.
    @Test
    func theListIsTheStacksChainsWithTheLooksOfTheirEntries() throws {
        let people = ChainMock.makeRemoteChain(id: Self.stackPeople.chainId, name: "People", options: ["testnet"])
        let hydration = ChainMock.makeRemoteChain(id: "hydration", name: "Hydration")
        let remoteConfig = Self.remoteConfig(listing: [people, hydration])
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople])

        let chains = try source.chains()

        let model = Self.remoteChain(
            Self.stackPeople,
            name: "People",
            assets: people.assets,
            addressPrefix: people.addressPrefix,
            options: ["testnet"]
        )
        #expect(chains == [StackChain(hostChain: Self.stackPeople, model: model, hasLooks: true)])
    }

    /// A product can reach any chain of the stack through the app, so one that Remote Config says nothing of is
    /// listed too.
    @Test
    func aStackChainWithoutAnEntryIsListed() throws {
        let storage = Self.chain(role: "Web3Storage", chainId: "previewnet/Web3Storage")
        let remoteConfig = Self.remoteConfig(listing: [])
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [storage])

        let chains = try source.chains()

        let model = Self.remoteChain(storage, name: "Web3Storage", assets: [], addressPrefix: 42)
        #expect(chains == [StackChain(hostChain: storage, model: model, hasLooks: false)])
    }

    /// The stack has all a chain needs to run, so an entry the app cannot read, of any chain, must not keep the stack's
    /// chains from it. A fresh install would have none and stop at launch.
    @Test
    func anEntryThatCannotBeReadIsSkipped() throws {
        let people = ChainMock.makeRemoteChain(id: Self.stackPeople.chainId, name: "Polkadot People")
        let remoteConfig = MockRemoteConfigManager()
        remoteConfig.chainConfigToReturn = try Data(#"[{"chainId":"hydration"},"#.utf8)
            + JSONEncoder().encode(people) + Data("]".utf8)
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople])

        let chains = try source.chains()

        #expect(chains.map(\.model.name) == ["Polkadot People"])
    }

    /// An entry of another network gives the chain that network's assets and address prefix, which only the log shows.
    /// The chain is still listed, since a testnet wipe changes the genesis hash too.
    @Test
    func anEntryWithAnotherGenesisHashIsLoggedAndStillUsed() throws {
        let bulletin = Self.chain(role: "Bulletin", chainId: AppConfig.Chains.bulletInChain)
        let otherGenesis = String(repeating: "cd", count: 32)
        let remoteConfig = Self.remoteConfig(listing: [
            ChainMock.makeRemoteChain(id: Self.stackPeople.chainId, name: "Other People", genesisHash: otherGenesis),
            ChainMock.makeRemoteChain(id: bulletin.chainId, name: "Bulletin", genesisHash: bulletin.genesisHash.toHex())
        ])
        let logger = RecordingLogger()
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople, bulletin], logger: logger)

        let chains = try source.chains()

        #expect(chains.map(\.model.name) == ["Other People", "Bulletin"])
        #expect(logger.lines == [
            .warning(
                "[ChainSync] Remote Config's \(Self.stackPeople.chainId) has genesis \(otherGenesis), "
                    + "the stack's has \(Self.stackPeople.genesisHash.toHex())"
            )
        ])
    }

    /// The app looks for the HOP nodes on the Bulletin chain, and takes a chain without a parent for a relay chain.
    @Test
    func theBulletinChainHasTheHopNodesAndEveryParachainTheRelay() throws {
        let relay = Self.chain(role: "Relay", chainId: AppConfig.Chains.relayChain)
        let bulletin = Self.chain(role: "Bulletin", chainId: AppConfig.Chains.bulletInChain)
        let remoteConfig = Self.remoteConfig(listing: [])
        let source = Self.source(
            remoteConfig: remoteConfig,
            stackChains: [relay, Self.stackPeople, bulletin],
            hopNodes: ["wss://hop.stack.example"]
        )

        let chains = try source.chains()

        let hop = try RemoteChainExternalApiSet(
            transactionHistory: nil,
            hop: [#require(URL(string: "wss://hop.stack.example"))]
        )
        #expect(chains.map(\.model.parentId) == [nil, relay.chainId, relay.chainId])
        #expect(chains.map(\.model.externalApi) == [nil, nil, hop])
    }

    /// An app that cannot read its stack does not know its chains. The read fails, so the sync keeps the chains it has.
    @Test
    func withoutStackServicesTheReadFails() throws {
        let remoteConfig = Self.remoteConfig(listing: [ChainMock.makeRemoteChain(name: "People")])
        let source = Self.source(remoteConfig: remoteConfig, stackChains: nil)

        #expect(throws: StackChainsSourceError.noStackServices) {
            try source.chains()
        }
    }

    /// Remote Config gives empty bytes for a key it does not hold. The read fails, so the sync keeps the chains it has.
    @Test
    func aListThatCannotBeReadFailsTheRead() throws {
        let remoteConfig = Self.remoteConfig(listing: [])
        remoteConfig.chainConfigToReturn = Data()
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople])

        #expect(throws: DecodingError.self) {
            try source.chains()
        }
    }
}

private extension StackChainsSourceTests {
    static let stackPeople = chain(role: "People", chainId: AppConfig.Chains.peopleChain)

    static func chain(role: String, chainId: String) -> HostChain {
        HostChain(
            role: role,
            chainId: chainId,
            genesisHash: Data(repeating: 0xAB, count: 32),
            rpc: ["wss://\(role).stack.example"],
            cacheKey: "0x4d43:1:abab"
        )
    }

    /// `chain` as the registry takes it, when it has no parent and no HOP nodes.
    static func remoteChain(
        _ chain: HostChain,
        name: String,
        assets: [RemoteAssetModel],
        addressPrefix: UInt16,
        options: [String]? = nil
    ) -> RemoteChainModel {
        RemoteChainModel(
            chainId: chain.chainId,
            parentId: nil,
            name: name,
            assets: assets,
            nodes: chain.rpc.map { RemoteChainNodeModel(url: $0, name: $0, features: nil) },
            nodeSelectionStrategy: "uniform",
            addressPrefix: addressPrefix,
            genesisHash: chain.genesisHash.toHex(),
            types: nil,
            icon: nil,
            options: options,
            externalApi: nil,
            explorers: nil,
            additional: nil
        )
    }

    static func remoteConfig(listing chains: [RemoteChainModel]) -> MockRemoteConfigManager {
        let remoteConfig = MockRemoteConfigManager()
        remoteConfig.chainsToReturn = chains
        return remoteConfig
    }

    /// The source holds `remoteConfig` unowned, so the test keeps it.
    static func source(
        remoteConfig: MockRemoteConfigManager,
        stackChains: [HostChain]?,
        hopNodes: [String] = [],
        logger: LoggerProtocol = StubLogger()
    ) -> StackChainsSource {
        let services = stackChains.map { chains in
            var services = LaunchedServices.stub.services
            services.chains = chains
            services.hopNodes = hopNodes
            return services
        }
        return StackChainsSource(
            remoteConfig: remoteConfig,
            launchServices: { services },
            logger: logger
        )
    }
}
