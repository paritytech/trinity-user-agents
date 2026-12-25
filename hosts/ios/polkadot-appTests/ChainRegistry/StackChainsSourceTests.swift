import Foundation
import Operation_iOS
import Testing
import ChainRegistry
import SubstrateSdk
import TrUAPIHost

@testable import polkadot_app

@Suite(.timeLimit(.minutes(1)))
struct StackChainsSourceTests {
    /// The wallet has to reach a stack chain on the nodes the core runs it on, or the two would show different chains.
    /// The app keeps the runtime metadata of the chains its own features read, and knows their block time, without
    /// which a transaction would expire several times sooner than the app says.
    @Test
    func theListIsTheStacksChains() throws {
        let storage = Self.chain(role: "Web3Storage")
        let source = Self.source(stackChains: [Self.stackPeople, storage])

        let chains = try source.chains(installed: [])

        let people = Self.remoteChain(
            Self.stackPeople,
            options: ["fullSyncByDefault"],
            additional: .dictionaryValue(["defaultBlockTime": .unsignedIntValue(2_000)])
        )
        #expect(chains == [
            StackChain(hostChain: Self.stackPeople, model: people),
            StackChain(hostChain: storage, model: Self.remoteChain(storage))
        ])
    }

    /// The app pays in the asset it finds under the kept id, and shows amounts with its decimals. An asset keyed or
    /// formatted otherwise than its chain says sends payments to the wrong asset or shows amounts off by orders of
    /// magnitude.
    @Test
    func aChainHasTheNativeTokenAndThePaymentAssetItNames() throws {
        let facts = ChainFacts(
            nativeToken: Token(symbol: "PAS", decimals: 10),
            addressPrefix: nil,
            paymentAsset: Self.heldPusd
        )
        let source = Self.source(stackChains: [Self.stackPeople], chainFacts: [Self.stackPeople.role: facts])

        let chains = try source.chains(installed: [])

        let native = Self.asset(id: 0, symbol: "PAS", precision: 10)
        let payment = Self.asset(
            id: 1,
            symbol: "pUSD",
            precision: 6,
            priceId: "tether",
            type: "statemine",
            typeExtras: .dictionaryValue([
                "assetId": .stringValue("0x010300711704320576c8eb0b"),
                "palletName": .stringValue("Assets")
            ])
        )
        #expect(chains.map(\.model.assets) == [[native, payment]])
    }

    /// When the stack changes its payment asset, the core knows the new one only after it has read the chain. An app
    /// that lost the old one until then would open without its chats and wallet.
    @Test
    func anInstalledPaymentAssetStaysUntilTheCoreHasReadTheNextOne() throws {
        let before = try Self.source(paymentAsset: "pUSD").chains(installed: [])
        let installed = before.map { ChainMock.makeChainModel(from: $0.model, order: 0) }

        let unread = try Self.source(paymentAsset: nil).chains(installed: installed)
        let read = try Self.source(paymentAsset: "pEUR").chains(installed: installed)

        #expect(unread.map(\.model) == before.map(\.model))
        #expect(read.map { $0.model.assets.map(\.symbol) } == [["pEUR"]])
    }

    /// Every app shows an address in the format its chain declares. Until that is known it shows the generic Substrate
    /// format, which every wallet reads.
    @Test
    func theAddressPrefixIsTheOneTheChainDeclares() throws {
        let bulletin = Self.chain(role: "Bulletin")
        let source = Self.source(
            stackChains: [Self.stackPeople, bulletin],
            chainFacts: [Self.stackPeople.role: ChainFacts(nativeToken: nil, addressPrefix: 2, paymentAsset: nil)]
        )

        let chains = try source.chains(installed: [])

        #expect(chains.map(\.model.addressPrefix) == [2, 42])
    }

    /// The app looks for the HOP nodes on the Bulletin chain, and takes a chain without a parent for a relay chain.
    @Test
    func theBulletinChainHasTheHopNodesAndEveryParachainTheRelay() throws {
        let relay = Self.chain(role: "Relay")
        let bulletin = Self.chain(role: "Bulletin")
        let source = Self.source(
            stackChains: [relay, Self.stackPeople, bulletin],
            hopNodes: ["wss://hop.stack.example"]
        )

        let chains = try source.chains(installed: [])

        let hop = try RemoteChainExternalApiSet(
            transactionHistory: nil,
            hop: [#require(URL(string: "wss://hop.stack.example"))]
        )
        #expect(chains.map(\.model.parentId) == [nil, relay.role, relay.role])
        #expect(chains.map(\.model.externalApi) == [nil, nil, hop])
    }

    /// An app that cannot read its stack does not know its chains. The read fails, so the sync keeps the chains it has.
    @Test
    func withoutStackServicesTheReadFails() throws {
        let source = Self.source(stackChains: nil)

        #expect(throws: StackChainsSourceError.noStackServices) {
            try source.chains(installed: [])
        }
    }

    /// Listed without their facts, the chains would replace the installed ones and lose their tokens and address
    /// prefixes. The read fails instead, so the sync keeps the chains it has.
    @Test
    func factsThatCannotBeReadFailTheRead() throws {
        let source = StackChainsSource(
            launchServices: { LaunchedServices.stub.services },
            chainFacts: { _ in throw BaseOperationError.unexpectedDependentResult }
        )

        #expect(throws: BaseOperationError.unexpectedDependentResult) {
            try source.chains(installed: [])
        }
    }
}

private extension StackChainsSourceTests {
    static let stackPeople = chain(role: "People")

    /// pUSD as the core describes it on People.
    static let heldPusd = HeldAsset(
        assetId: 1,
        token: Token(symbol: "pUSD", decimals: 6),
        pallet: "Assets",
        key: "0x010300711704320576c8eb0b"
    )

    static func asset(
        id: RemoteAssetModel.Id,
        symbol: String,
        precision: UInt16,
        priceId: String? = nil,
        type: String? = nil,
        typeExtras: JSON? = nil
    ) -> RemoteAssetModel {
        RemoteAssetModel(
            assetId: id,
            icon: nil,
            name: nil,
            symbol: symbol,
            precision: precision,
            priceId: priceId,
            staking: nil,
            type: type,
            typeExtras: typeExtras,
            buyProviders: nil
        )
    }

    static func chain(role: String) -> HostChain {
        HostChain(
            role: role,
            genesisHash: Data(repeating: 0xAB, count: 32),
            rpc: ["wss://\(role).stack.example"],
            cacheKey: "0x4d43:1:abab"
        )
    }

    /// The parachain `chain` as the registry takes it, when nothing is known of it and it has no HOP nodes.
    static func remoteChain(
        _ chain: HostChain,
        options: [String]? = nil,
        additional: JSON? = nil
    ) -> RemoteChainModel {
        RemoteChainModel(
            chainId: chain.role,
            parentId: "Relay",
            name: chain.role,
            assets: [],
            nodes: chain.rpc.map { RemoteChainNodeModel(url: $0, name: $0, features: nil) },
            nodeSelectionStrategy: "uniform",
            addressPrefix: 42,
            genesisHash: chain.genesisHash.toHex(),
            types: nil,
            icon: nil,
            options: options,
            externalApi: nil,
            explorers: nil,
            additional: additional
        )
    }

    /// The source of a stack whose People chain pays in the asset with the symbol `paymentAsset`, or in one the core
    /// has not read.
    static func source(paymentAsset: String?) -> StackChainsSource {
        let held = paymentAsset.map { symbol in
            HeldAsset(
                assetId: UInt32(AppConfig.Assets.mainAsset.assetId),
                token: Token(symbol: symbol, decimals: 6),
                pallet: heldPusd.pallet,
                key: heldPusd.key
            )
        }
        let facts = ChainFacts(nativeToken: nil, addressPrefix: nil, paymentAsset: held)
        return source(stackChains: [stackPeople], chainFacts: [stackPeople.role: facts])
    }

    static func source(
        stackChains: [HostChain]?,
        hopNodes: [String] = [],
        chainFacts: [String: ChainFacts] = [:]
    ) -> StackChainsSource {
        let services = stackChains.map { chains in
            var services = LaunchedServices.stub.services
            services.chains = chains
            services.hopNodes = hopNodes
            return services
        }
        return StackChainsSource(
            launchServices: { services },
            chainFacts: { _ in chainFacts }
        )
    }
}
