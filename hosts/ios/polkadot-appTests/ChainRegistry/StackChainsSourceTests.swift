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
    func theListIsTheStacksChains() async throws {
        let storage = Self.chain(role: "Web3Storage", chainId: "previewnet/Web3Storage")
        let chainCaches = RecordingChainCaches()
        let source = Self.source(stackChains: [Self.stackPeople, storage], chainCaches: chainCaches)

        let chains = try await source.chains()

        #expect(chains == [
            Self.remoteChain(
                Self.stackPeople,
                options: ["fullSyncByDefault"],
                additional: .dictionaryValue(["defaultBlockTime": .unsignedIntValue(2_000)])
            ),
            Self.remoteChain(storage)
        ])
        #expect(chainCaches.droppedFor == [[Self.stackPeople, storage]])
    }

    /// The app pays in the asset it finds under the kept id, and shows amounts with its decimals. An asset keyed or
    /// formatted otherwise than its chain says sends payments to the wrong asset or shows amounts off by orders of
    /// magnitude.
    @Test
    func aChainHasTheNativeTokenAndThePaymentAssetItNames() async throws {
        let facts = ChainFacts(
            nativeToken: Token(symbol: "PAS", decimals: 10),
            addressPrefix: nil,
            paymentAsset: Self.heldPusd
        )
        let source = Self.source(stackChains: [Self.stackPeople], chainFacts: [Self.stackPeople.chainId: facts])

        let chains = try await source.chains()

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
        #expect(chains.map(\.assets) == [[native, payment]])
    }

    /// Every app shows an address in the format its chain declares. Until that is known it shows the generic Substrate
    /// format, which every wallet reads.
    @Test
    func theAddressPrefixIsTheOneTheChainDeclares() async throws {
        let bulletin = Self.chain(role: "Bulletin", chainId: AppConfig.Chains.bulletInChain)
        let source = Self.source(
            stackChains: [Self.stackPeople, bulletin],
            chainFacts: [Self.stackPeople.chainId: ChainFacts(nativeToken: nil, addressPrefix: 2, paymentAsset: nil)]
        )

        let chains = try await source.chains()

        #expect(chains.map(\.addressPrefix) == [2, 42])
    }

    /// The app looks for the HOP nodes on the Bulletin chain, and takes a chain without a parent for a relay chain.
    @Test
    func theBulletinChainHasTheHopNodesAndEveryParachainTheRelay() async throws {
        let relay = Self.chain(role: "Relay", chainId: AppConfig.Chains.relayChain)
        let bulletin = Self.chain(role: "Bulletin", chainId: AppConfig.Chains.bulletInChain)
        let source = Self.source(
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
        let chainCaches = RecordingChainCaches()
        let source = Self.source(stackChains: nil, chainCaches: chainCaches)

        await #expect(throws: StackChainsSourceError.noStackServices) {
            try await source.chains()
        }
        #expect(chainCaches.droppedFor == [])
    }

    /// When the read fails the sync keeps the chains it has, which still match their caches, so nothing is dropped. The
    /// facts cannot be read while the core's database does not open.
    @Test
    func factsThatCannotBeReadDropNoCache() async throws {
        let chainCaches = RecordingChainCaches()
        let source = StackChainsSource(
            launchServices: { LaunchedServices.stub.services },
            chainFacts: { _ in throw BaseOperationError.unexpectedDependentResult },
            chainCaches: chainCaches
        )

        await #expect(throws: BaseOperationError.unexpectedDependentResult) {
            try await source.chains()
        }
        #expect(chainCaches.droppedFor == [])
    }

    /// Saving a moved chain over caches that are still there would let the wallet read the old chain's data under its
    /// id. A failed drop fails the read instead, so the sync keeps the chains it has and the next sync drops again.
    @Test
    func aFailedCacheDropFailsTheRead() async throws {
        let chainCaches = RecordingChainCaches()
        chainCaches.failure = BaseOperationError.unexpectedDependentResult
        let source = Self.source(stackChains: [Self.stackPeople], chainCaches: chainCaches)

        await #expect(throws: BaseOperationError.unexpectedDependentResult) {
            try await source.chains()
        }
    }
}

private extension StackChainsSourceTests {
    static let stackPeople = chain(role: "People", chainId: AppConfig.Chains.peopleChain)

    /// pUSD as the core read it on People.
    static let heldPusd = HeldAsset(
        assetId: 1,
        token: Token(symbol: "pUSD", decimals: 6),
        pallet: "Assets",
        key: "0x010300711704320576c8eb0b",
        isSufficient: true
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

    static func chain(role: String, chainId: String) -> HostChain {
        HostChain(
            role: role,
            chainId: chainId,
            genesisHash: Data(repeating: 0xAB, count: 32),
            rpc: ["wss://\(role).stack.example"],
            cacheKey: "0x4d43:1:abab"
        )
    }

    /// `chain` as the registry takes it, when nothing is known of it and it has no parent and no HOP nodes.
    static func remoteChain(
        _ chain: HostChain,
        options: [String]? = nil,
        additional: JSON? = nil
    ) -> RemoteChainModel {
        RemoteChainModel(
            chainId: chain.chainId,
            parentId: nil,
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

    static func source(
        stackChains: [HostChain]?,
        hopNodes: [String] = [],
        chainFacts: [String: ChainFacts] = [:],
        chainCaches: RecordingChainCaches = RecordingChainCaches()
    ) -> StackChainsSource {
        let services = stackChains.map { chains in
            var services = LaunchedServices.stub.services
            services.chains = chains
            services.hopNodes = hopNodes
            return services
        }
        return StackChainsSource(
            launchServices: { services },
            chainFacts: { _ in chainFacts },
            chainCaches: chainCaches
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
