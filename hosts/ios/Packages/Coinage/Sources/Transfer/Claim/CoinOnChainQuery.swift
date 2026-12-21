import AsyncExtensions
import Foundation
import Operation_iOS
import StructuredConcurrency
import SubstrateSdk
import SubstrateStorageQuery
import SubstrateStorageSubscription
import SubstrateSdkExt
import Individuality

/// What the chain shows for the coins a claim waits on: the ones of the app's Coinage instance it can
/// claim, and the foreign coins it must refuse, with their Coinage instance.
struct CoinInfosSnapshot: Equatable {
    var claimable: [Data: ClaimableCoinInfo] = [:]
    var foreign: [Data: CoinageInstanceId] = [:]
}

/// Batch-fetches on-chain coin state for given public keys.
protocol CoinOnChainQuerying: Sendable {
    /// Reads `CoinsByOwner` for multiple public keys at a specific block hash, judged against the app's
    /// Coinage instance. Returns one read per key, in input order.
    func fetchCoinReads(for publicKeys: [Data], atBlockHash: Data?) async throws -> [OnChainCoinRead]

    /// Subscribes to on-chain coin state for `publicKeys`, yielding on every block where any of them
    /// change: the claimable coins with their value exponent, and the foreign coins. A key that goes absent
    /// (spent) drops out; a never-landed coin never appears. Callers bound the wait themselves.
    func subscribeCoinInfos(for publicKeys: [Data]) -> AnyAsyncSequence<CoinInfosSnapshot>
}

extension CoinOnChainQuerying {
    /// Fetches on-chain coins of the app's Coinage instance at a specific block hash; a foreign coin
    /// reads as `nil`. Returns an array of optionals in the same order as the input keys.
    func fetchCoins(for publicKeys: [Data], atBlockHash: Data?) async throws -> [CoinSyncResult.OnChainCoin?] {
        try await fetchCoinReads(for: publicKeys, atBlockHash: atBlockHash).map(\.coin)
    }

    /// Fetches on-chain coins for multiple public keys in a single RPC call.
    /// Returns an array of optionals in the same order as the input keys.
    func fetchCoins(for publicKeys: [Data]) async throws -> [CoinSyncResult.OnChainCoin?] {
        try await fetchCoins(for: publicKeys, atBlockHash: nil)
    }
}

/// Default implementation that queries the Coinage pallet storage via RPC.
final class CoinOnChainQueryService: CoinOnChainQuerying, @unchecked Sendable {
    private let instanceId: CoinageInstanceId
    private let connection: any JSONRPCEngine
    private let runtimeService: any RuntimeCodingServiceProtocol
    private let storageRequestFactory: any StorageRequestFactoryProtocol

    init(
        instanceId: CoinageInstanceId,
        connection: any JSONRPCEngine,
        runtimeService: any RuntimeCodingServiceProtocol,
        storageRequestFactory: any StorageRequestFactoryProtocol
    ) {
        self.instanceId = instanceId
        self.connection = connection
        self.runtimeService = runtimeService
        self.storageRequestFactory = storageRequestFactory
    }

    func fetchCoinReads(for publicKeys: [Data], atBlockHash: Data?) async throws -> [OnChainCoinRead] {
        guard !publicKeys.isEmpty else { return [] }

        let coderFactory = try await runtimeService.fetchCoderFactoryOperation().asyncExecute()
        let coinPath = CoinagePallet.Storage.coinsByOwner

        let queryWrapper: CompoundOperationWrapper<[StorageResponse<CoinSyncResult.OnChainCoin>]> =
            storageRequestFactory.queryItems(
                engine: connection,
                keyParams: { publicKeys.map { BytesCodable(wrappedValue: $0) } },
                factory: { coderFactory },
                storagePath: coinPath(),
                options: StorageQueryListOptions(atBlock: atBlockHash)
            )

        let responses = try await queryWrapper.asyncExecute()
        return responses.map { $0.value.read(in: instanceId) }
    }

    func subscribeCoinInfos(for publicKeys: [Data]) -> AnyAsyncSequence<CoinInfosSnapshot> {
        guard !publicKeys.isEmpty else {
            return AsyncStream<CoinInfosSnapshot> { $0.finish() }.eraseToAnyAsyncSequence()
        }

        let dataByHex = Dictionary(publicKeys.map { ($0.toHex(), $0) }, uniquingKeysWith: { first, _ in first })

        return subscribeCoinReads(for: publicKeys)
            .scan([String: OnChainCoinRead]()) { accumulated, reads in
                accumulated.merging(reads) { _, latest in latest }
            }
            .map { readsByHex -> CoinInfosSnapshot in
                var snapshot = CoinInfosSnapshot()
                for (hex, read) in readsByHex {
                    guard let key = dataByHex[hex] else { continue }
                    switch read {
                    case let .present(coin):
                        snapshot.claimable[key] = ClaimableCoinInfo(exponent: Int16(coin.value), age: coin.age)
                    case let .foreign(instanceId):
                        snapshot.foreign[key] = instanceId
                    case .absent:
                        break
                    }
                }
                return snapshot
            }
            .eraseToAnyAsyncSequence()
    }

    /// Opens a Substrate storage subscription for `CoinsByOwner` entries keyed by public key.
    ///
    /// Uses the same `MapSubscriptionRequest` + `CallbackBatchStorageSubscription` pattern
    /// as `CoinStateSyncService.performSync()`. The returned stream emits each key's read against the
    /// app's Coinage instance on every block where any of the watched storage keys change.
    private func subscribeCoinReads(for publicKeys: [Data]) -> AnyAsyncSequence<[String: OnChainCoinRead]> {
        let requests: [BatchStorageSubscriptionRequest] = publicKeys.map { publicKey in
            let mappingKey = publicKey.toHex()
            let storagePath = CoinagePallet.Storage.coinsByOwner
            let innerRequest = MapSubscriptionRequest(
                storagePath: storagePath(),
                localKey: "",
                keyParamClosure: { BytesCodable(wrappedValue: publicKey) }
            )
            return BatchStorageSubscriptionRequest(innerRequest: innerRequest, mappingKey: mappingKey)
        }

        let results: AnyAsyncSequence<CoinSyncResult> = CallbackBatchStorageSubscription.asyncStream(
            requests: requests,
            connection: connection,
            runtimeService: runtimeService,
            logger: nil
        )

        return results
            .map { [instanceId] in $0.reads(in: instanceId) }
            .eraseToAnyAsyncSequence()
    }
}
