import Foundation
import Operation_iOS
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
    func theListIsTheStacksChainsWithTheLooksOfTheirEntries() async throws {
        let people = ChainMock.makeRemoteChain(id: Self.stackPeople.chainId, name: "People", options: ["testnet"])
        let hydration = ChainMock.makeRemoteChain(id: "hydration", name: "Hydration")
        let remoteConfig = Self.remoteConfig(listing: [people, hydration])
        let chainCaches = RecordingChainCaches()
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople], chainCaches: chainCaches)

        let chains = try await source.chains()

        #expect(chains == [
            Self.remoteChain(
                Self.stackPeople,
                name: "People",
                assets: people.assets,
                addressPrefix: people.addressPrefix,
                options: ["testnet"]
            )
        ])
        #expect(chainCaches.droppedFor == [[Self.stackPeople]])
    }

    /// A product can reach any chain of the stack through the app, so one that Remote Config says nothing of is
    /// listed too.
    @Test
    func aStackChainWithoutAnEntryIsListed() async throws {
        let storage = Self.chain(role: "Web3Storage", chainId: "previewnet/Web3Storage")
        let remoteConfig = Self.remoteConfig(listing: [])
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [storage])

        let chains = try await source.chains()

        #expect(chains == [Self.remoteChain(storage, name: "Web3Storage", assets: [], addressPrefix: 42)])
    }

    /// The chain decides what names the asset and how its amounts read: an entry that names another asset or the wrong
    /// decimals sends payments to the wrong asset or shows amounts off by orders of magnitude. The entry still says how
    /// the app shows the asset, and every other asset stays as the entry has it.
    @Test
    func thePaymentAssetIsAsItsChainSays() async throws {
        let native = ChainMock.makeRemoteAsset()
        let listed = Self.pusd(symbol: "OLD", precision: 18, typeExtras: nil)
        let people = Self.people(assets: [native, listed])
        let remoteConfig = Self.remoteConfig(listing: [people])
        let source = Self.source(
            remoteConfig: remoteConfig,
            stackChains: [Self.stackPeople],
            chainFacts: [
                Self.stackPeople.chainId: ChainFacts(
                    nativeToken: nil,
                    addressPrefix: nil,
                    paymentAsset: Self.heldPusd
                )
            ]
        )

        let chains = try await source.chains()

        let read = Self.pusd(symbol: "pUSD", precision: 6, typeExtras: Self.pusdExtras)
        #expect(chains.map(\.assets) == [[native, read]])
    }

    /// Without the asset under its kept id the app has nothing to pay in, so a chain whose entry lacks it gets it.
    @Test
    func thePaymentAssetIsAddedToAnEntryWithoutIt() async throws {
        let native = ChainMock.makeRemoteAsset()
        let remoteConfig = Self.remoteConfig(listing: [Self.people(assets: [native])])
        let source = Self.source(
            remoteConfig: remoteConfig,
            stackChains: [Self.stackPeople],
            chainFacts: [
                Self.stackPeople.chainId: ChainFacts(
                    nativeToken: nil,
                    addressPrefix: nil,
                    paymentAsset: Self.heldPusd
                )
            ]
        )

        let chains = try await source.chains()

        let added = RemoteAssetModel(
            assetId: 1,
            icon: nil,
            name: nil,
            symbol: "pUSD",
            precision: 6,
            priceId: nil,
            staking: nil,
            type: "statemine",
            typeExtras: Self.pusdExtras,
            buyProviders: nil
        )
        #expect(chains.map(\.assets) == [[native, added]])
    }

    /// A build whose entry describes another network's token shows the token of the chain it runs on, so balances are
    /// not off by a power of ten. A chain whose entry lists no native asset shows none, and reading its token must not
    /// add one.
    @Test
    func theNativeAssetTakesTheTokenItsChainNames() async throws {
        let bulletin = Self.chain(role: "Bulletin", chainId: AppConfig.Chains.bulletInChain)
        let listed = Self.pusd(symbol: "pUSD", precision: 6, typeExtras: Self.pusdExtras)
        let remoteConfig = Self.remoteConfig(listing: [Self.people(assets: [ChainMock.makeRemoteAsset(), listed])])
        let facts = ChainFacts(
            nativeToken: Token(symbol: "PAS", decimals: 12),
            addressPrefix: nil,
            paymentAsset: nil
        )
        let source = Self.source(
            remoteConfig: remoteConfig,
            stackChains: [Self.stackPeople, bulletin],
            chainFacts: [Self.stackPeople.chainId: facts, bulletin.chainId: facts]
        )

        let chains = try await source.chains()

        let native = ChainMock.makeRemoteAsset(symbol: "PAS", precision: 12)
        #expect(chains.map(\.assets) == [[native, listed], []])
    }

    /// Every app shows an address in the format its chain declares, whatever format Remote Config lists for it.
    @Test
    func theAddressPrefixIsTheOneTheChainDeclares() async throws {
        let bulletin = Self.chain(role: "Bulletin", chainId: AppConfig.Chains.bulletInChain)
        let remoteConfig = Self.remoteConfig(listing: [
            Self.people(assets: []),
            Self.remoteChain(bulletin, name: "Bulletin", assets: [], addressPrefix: 7)
        ])
        let source = Self.source(
            remoteConfig: remoteConfig,
            stackChains: [Self.stackPeople, bulletin],
            chainFacts: [Self.stackPeople.chainId: ChainFacts(nativeToken: nil, addressPrefix: 2, paymentAsset: nil)]
        )

        let chains = try await source.chains()

        #expect(chains.map(\.addressPrefix) == [2, 7])
    }

    /// The stack has all a chain needs to run, so an entry the app cannot read, of any chain, must not keep the stack's
    /// chains from it. A fresh install would have none and stop at launch.
    @Test
    func anEntryThatCannotBeReadIsSkipped() async throws {
        let people = ChainMock.makeRemoteChain(id: Self.stackPeople.chainId, name: "Polkadot People")
        let remoteConfig = MockRemoteConfigManager()
        remoteConfig.chainConfigToReturn = try Data(#"[{"chainId":"hydration"},"#.utf8)
            + JSONEncoder().encode(people) + Data("]".utf8)
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople])

        let chains = try await source.chains()

        #expect(chains.map(\.name) == ["Polkadot People"])
    }

    /// An entry of another network gives the chain that network's assets and address prefix, which only the log shows.
    /// The chain is still listed, since a testnet wipe changes the genesis hash too.
    @Test
    func anEntryWithAnotherGenesisHashIsLoggedAndStillUsed() async throws {
        let bulletin = Self.chain(role: "Bulletin", chainId: AppConfig.Chains.bulletInChain)
        let otherGenesis = String(repeating: "cd", count: 32)
        let remoteConfig = Self.remoteConfig(listing: [
            ChainMock.makeRemoteChain(id: Self.stackPeople.chainId, name: "Other People", genesisHash: otherGenesis),
            ChainMock.makeRemoteChain(id: bulletin.chainId, name: "Bulletin", genesisHash: bulletin.genesisHash.toHex())
        ])
        let logger = RecordingLogger()
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople, bulletin], logger: logger)

        let chains = try await source.chains()

        #expect(chains.map(\.name) == ["Other People", "Bulletin"])
        #expect(logger.lines == [
            .warning(
                "[ChainSync] Remote Config's \(Self.stackPeople.chainId) has genesis \(otherGenesis), "
                    + "the stack's has \(Self.stackPeople.genesisHash.toHex())"
            )
        ])
    }

    /// The app looks for the HOP nodes on the Bulletin chain, and takes a chain without a parent for a relay chain.
    @Test
    func theBulletinChainHasTheHopNodesAndEveryParachainTheRelay() async throws {
        let relay = Self.chain(role: "Relay", chainId: AppConfig.Chains.relayChain)
        let bulletin = Self.chain(role: "Bulletin", chainId: AppConfig.Chains.bulletInChain)
        let remoteConfig = Self.remoteConfig(listing: [])
        let source = Self.source(
            remoteConfig: remoteConfig,
            stackChains: [relay, Self.stackPeople, bulletin],
            hopNodes: ["wss://hop.stack.example"]
        )

        let chains = try await source.chains()

        let hop = try RemoteChainExternalApiSet(
            transactionHistory: nil,
            hop: [#require(URL(string: "wss://hop.stack.example"))]
        )
        #expect(chains.map(\.parentId) == [nil, relay.chainId, relay.chainId])
        #expect(chains.map(\.externalApi) == [nil, nil, hop])
    }

    /// An app that cannot read its stack does not know its chains. The read fails before any cache is dropped, so the
    /// sync keeps the chains it has.
    @Test
    func withoutStackServicesTheReadFails() async throws {
        let remoteConfig = Self.remoteConfig(listing: [ChainMock.makeRemoteChain(name: "People")])
        let chainCaches = RecordingChainCaches()
        let source = Self.source(remoteConfig: remoteConfig, stackChains: nil, chainCaches: chainCaches)

        await #expect(throws: StackChainsSourceError.noStackServices) {
            try await source.chains()
        }
        #expect(chainCaches.droppedFor == [])
    }

    /// When the read fails the sync keeps the chains it has, which still match their caches, so nothing is dropped.
    /// Remote Config gives empty bytes for a key it does not hold.
    @Test
    func aListThatCannotBeReadDropsNoCache() async throws {
        let remoteConfig = Self.remoteConfig(listing: [])
        remoteConfig.chainConfigToReturn = Data()
        let chainCaches = RecordingChainCaches()
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople], chainCaches: chainCaches)

        await #expect(throws: DecodingError.self) {
            try await source.chains()
        }
        #expect(chainCaches.droppedFor == [])
    }

    /// Saving a moved chain over caches that are still there would let the wallet read the old chain's data under its
    /// id. A failed drop fails the read instead, so the sync keeps the chains it has and the next sync drops again.
    @Test
    func aFailedCacheDropFailsTheRead() async throws {
        let remoteConfig = Self.remoteConfig(listing: [])
        let chainCaches = RecordingChainCaches()
        chainCaches.failure = BaseOperationError.unexpectedDependentResult
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople], chainCaches: chainCaches)

        await #expect(throws: BaseOperationError.unexpectedDependentResult) {
            try await source.chains()
        }
    }
}

private extension StackChainsSourceTests {
    static let stackPeople = chain(role: "People", chainId: AppConfig.Chains.peopleChain)

    static let pusdExtras = JSON.dictionaryValue([
        "assetId": .stringValue("0x010300711704320576c8eb0b"),
        "palletName": .stringValue("Assets")
    ])

    /// pUSD as the core describes it on People.
    static let heldPusd = HeldAsset(
        assetId: 1,
        token: Token(symbol: "pUSD", decimals: 6),
        pallet: "Assets",
        key: "0x010300711704320576c8eb0b"
    )

    /// pUSD as an entry lists it, with the name, icon and price the app shows.
    static func pusd(symbol: String, precision: UInt16, typeExtras: JSON?) -> RemoteAssetModel {
        RemoteAssetModel(
            assetId: 1,
            icon: URL(string: "https://icons.example/pusd.svg"),
            name: "Digital dollar",
            symbol: symbol,
            precision: precision,
            priceId: "tether",
            staking: nil,
            type: "statemine",
            typeExtras: typeExtras,
            buyProviders: nil
        )
    }

    /// People's entry in Remote Config with these assets.
    static func people(assets: [RemoteAssetModel]) -> RemoteChainModel {
        remoteChain(stackPeople, name: "People", assets: assets, addressPrefix: 0)
    }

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
        chainFacts: [String: ChainFacts] = [:],
        chainCaches: RecordingChainCaches = RecordingChainCaches(),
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
            chainFacts: { _ in chainFacts },
            chainCaches: chainCaches,
            logger: logger
        )
    }
}

private final class RecordingChainCaches: StackChainCachesProtocol {
    private(set) var droppedFor: [[HostChain]] = []
    var failure: Error?

    func dropCaches(ofChainsIn chains: [HostChain]) async throws {
        droppedFor.append(chains)
        if let failure {
            throw failure
        }
    }
}
