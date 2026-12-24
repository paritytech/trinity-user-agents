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

        let chains = try source.chains(installed: [])

        let model = Self.remoteChain(
            Self.stackPeople,
            name: "People",
            assets: people.assets,
            addressPrefix: people.addressPrefix,
            options: ["testnet"]
        )
        #expect(chains == [StackChain(hostChain: Self.stackPeople, model: model, hasEntry: true)])
    }

    /// A product can reach any chain of the stack through the app, so one that Remote Config says nothing of is
    /// listed too.
    @Test
    func aStackChainWithoutAnEntryIsListed() throws {
        let storage = Self.chain(role: "Web3Storage", chainId: "previewnet/Web3Storage")
        let remoteConfig = Self.remoteConfig(listing: [])
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [storage])

        let chains = try source.chains(installed: [])

        let model = Self.remoteChain(storage, name: "Web3Storage", assets: [], addressPrefix: 42)
        #expect(chains == [StackChain(hostChain: storage, model: model, hasEntry: false)])
    }

    /// The chain decides what names the asset and how its amounts read: an entry that names another asset or the wrong
    /// decimals sends payments to the wrong asset or shows amounts off by orders of magnitude. The entry still says how
    /// the app shows the asset, and every other asset stays as the entry has it.
    @Test
    func thePaymentAssetIsAsItsChainSays() throws {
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

        let chains = try source.chains(installed: [])

        let read = Self.pusd(symbol: "pUSD", precision: 6, typeExtras: Self.pusdExtras)
        #expect(chains.map(\.model.assets) == [[native, read]])
    }

    /// Without the asset under its kept id the app has nothing to pay in, so a chain whose entry lacks it gets it.
    @Test
    func thePaymentAssetIsAddedToAnEntryWithoutIt() throws {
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

        let chains = try source.chains(installed: [])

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
        #expect(chains.map(\.model.assets) == [[native, added]])
    }

    /// Coinage and the chats need the People chain's main asset. A Remote Config entry that is missing or cannot be
    /// read must not take it from an installed app, which still follows the stack to the chain's new nodes. What the
    /// core says of the chain still applies, since payments go to the asset the installed chain names.
    @Test
    func anInstalledChainWithoutAnEntryKeepsWhatAnEarlierOneGave() throws {
        let installed = try Self.installedPeople(
            nodes: [],
            strategy: nil,
            genesisHash: nil,
            addressPrefix: 7,
            nativePrecision: 10,
            paymentAsset: Self.pusd(symbol: "OLD", precision: 18, typeExtras: nil)
        )
        let remoteConfig = Self.remoteConfig(listing: [])
        let source = Self.source(
            remoteConfig: remoteConfig,
            stackChains: [Self.stackPeople],
            chainFacts: [
                Self.stackPeople.chainId: ChainFacts(
                    nativeToken: Token(symbol: "PAS", decimals: 12),
                    addressPrefix: 2,
                    paymentAsset: Self.heldPusd
                )
            ]
        )

        let chain = try #require(source.chains(installed: [installed]).first)
        let updated = ChainModelConverter().update(
            localModel: installed,
            remoteModel: chain.model,
            additionalAssets: [],
            order: 0
        )

        let expected = try Self.installedPeople(
            nodes: Self.stackPeople.rpc.map { RemoteChainNodeModel(url: $0, name: $0, features: nil) },
            strategy: "uniform",
            genesisHash: Self.stackPeople.genesisHash.toHex(),
            addressPrefix: 2,
            nativePrecision: 12,
            paymentAsset: Self.pusd(symbol: "pUSD", precision: 6, typeExtras: Self.pusdExtras)
        )
        #expect(updated == expected)
    }

    /// A build whose entry describes another network's token shows the token of the chain it runs on, so balances are
    /// not off by a power of ten. A chain whose entry lists no native asset shows none, and reading its token must not
    /// add one.
    @Test
    func theNativeAssetTakesTheTokenItsChainNames() throws {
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

        let chains = try source.chains(installed: [])

        let native = ChainMock.makeRemoteAsset(symbol: "PAS", precision: 12)
        #expect(chains.map(\.model.assets) == [[native, listed], []])
    }

    /// Every app shows an address in the format its chain declares, whatever format Remote Config lists for it.
    @Test
    func theAddressPrefixIsTheOneTheChainDeclares() throws {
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

        let chains = try source.chains(installed: [])

        #expect(chains.map(\.model.addressPrefix) == [2, 7])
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

        let chains = try source.chains(installed: [])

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

        let chains = try source.chains(installed: [])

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

        let chains = try source.chains(installed: [])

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
            try source.chains(installed: [])
        }
    }

    /// Remote Config gives empty bytes for a key it does not hold. The read fails, so the sync keeps the chains it has.
    @Test
    func aListThatCannotBeReadFailsTheRead() throws {
        let remoteConfig = Self.remoteConfig(listing: [])
        remoteConfig.chainConfigToReturn = Data()
        let source = Self.source(remoteConfig: remoteConfig, stackChains: [Self.stackPeople])

        #expect(throws: DecodingError.self) {
            try source.chains(installed: [])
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

    /// People as the app saved it from an entry that gave every field an entry can give.
    static func installedPeople(
        nodes: [RemoteChainNodeModel],
        strategy: String?,
        genesisHash: String?,
        addressPrefix: UInt16,
        nativePrecision: UInt16,
        paymentAsset: RemoteAssetModel
    ) throws -> ChainModel {
        let icon = try #require(URL(string: "https://icons.example/people.svg"))
        let native = RemoteAssetModel(
            assetId: 0,
            icon: icon,
            name: "Paseo",
            symbol: "PAS",
            precision: nativePrecision,
            priceId: "polkadot",
            staking: ["nomination-pools"],
            type: "native",
            typeExtras: .dictionaryValue(["existentialDeposit": .stringValue("1")]),
            buyProviders: .dictionaryValue(["ramp": .stringValue("on")])
        )
        let remote = RemoteChainModel(
            chainId: stackPeople.chainId,
            parentId: nil,
            name: "Polkadot People",
            assets: [native, paymentAsset],
            nodes: nodes,
            nodeSelectionStrategy: strategy,
            addressPrefix: addressPrefix,
            genesisHash: genesisHash,
            types: ChainModel.TypesSettings(url: nil, overridesCommon: true),
            icon: icon,
            options: ["testnet"],
            externalApi: nil,
            explorers: [ChainModel.Explorer(name: "Explorer", account: nil, extrinsic: nil, event: nil)],
            additional: .dictionaryValue(["defaultBlockTime": .unsignedIntValue(6000)])
        )
        return ChainMock.makeChainModel(from: remote, order: 0)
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
            logger: logger
        )
    }
}
