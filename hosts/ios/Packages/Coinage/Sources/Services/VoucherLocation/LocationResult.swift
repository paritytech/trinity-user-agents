import Foundation
import SubstrateSdk
import SubstrateStorageSubscription
import Individuality

struct MemberStatusResult: BatchStorageSubscriptionResult {
    struct MemberUpdate {
        let publicKey: PublicKey
        let ringPosition: MembersPallet.RingPosition?
    }

    struct RingStatusUpdate {
        let recycler: RecyclerKey
        let ringKeysStatus: MembersPallet.RingKeysStatus?
    }

    /// The entry is created on the first unload, so an absent reading means "none yet", not "unknown".
    struct UnloadedCountUpdate {
        let recycler: RecyclerKey
        let unloadedCount: UInt32?
    }

    /// An unspent voucher has no alias row, so absent reads as unspent; only `.unloaded` proves a spend.
    struct AliasUpdate {
        let index: CoinageKeyIndex
        let aliasState: CoinagePallet.AliasState?
    }

    let ringPositionUpdates: [MemberUpdate]
    let ringStatusUpdates: [RingStatusUpdate]
    let unloadedCountUpdates: [UnloadedCountUpdate]
    let aliasUpdates: [AliasUpdate]
    let blockHash: BlockHashData?

    init(
        ringPositionUpdates: [MemberUpdate] = [],
        ringStatusUpdates: [RingStatusUpdate] = [],
        unloadedCountUpdates: [UnloadedCountUpdate] = [],
        aliasUpdates: [AliasUpdate] = [],
        blockHash: BlockHashData? = nil
    ) {
        self.ringPositionUpdates = ringPositionUpdates
        self.ringStatusUpdates = ringStatusUpdates
        self.unloadedCountUpdates = unloadedCountUpdates
        self.aliasUpdates = aliasUpdates
        self.blockHash = blockHash
    }

    init(
        values: [BatchStorageSubscriptionResultValue],
        blockHashJson: JSON,
        context: [CodingUserInfoKey: Any]?
    ) throws {
        var updates: [MemberUpdate] = []
        var ringStatusUpdates: [RingStatusUpdate] = []
        var unloadedCountUpdates: [UnloadedCountUpdate] = []
        var aliasUpdates: [AliasUpdate] = []

        for item in values {
            guard
                let mappingKey = item.mappingKey,
                let subKey = SubscriptionKey(mappingKey: mappingKey)
            else {
                continue
            }

            switch subKey {
            case let .member(publicKey):
                let ringPosition = try? item.value.map(
                    to: MembersPallet.RingPosition?.self,
                    with: context
                )

                updates.append(.init(
                    publicKey: publicKey,
                    ringPosition: ringPosition
                ))

            case let .ringStatus(recycler):
                let ringKeysStatus = try? item.value.map(
                    to: MembersPallet.RingKeysStatus?.self,
                    with: context
                )

                ringStatusUpdates.append(.init(
                    recycler: recycler,
                    ringKeysStatus: ringKeysStatus
                ))

            case let .unloadedCount(recycler):
                let count = try? item.value.map(
                    to: StringScaleMapper<UInt32>?.self,
                    with: context
                )

                unloadedCountUpdates.append(.init(
                    recycler: recycler,
                    unloadedCount: count?.value
                ))

            case let .alias(index):
                let aliasState = try? item.value.map(
                    to: CoinagePallet.AliasState?.self,
                    with: context
                )

                aliasUpdates.append(.init(index: index, aliasState: aliasState))
            }
        }

        ringPositionUpdates = updates
        self.ringStatusUpdates = ringStatusUpdates
        self.unloadedCountUpdates = unloadedCountUpdates
        self.aliasUpdates = aliasUpdates
        blockHash = try blockHashJson.map(to: BlockHashData?.self, with: context)
    }
}
