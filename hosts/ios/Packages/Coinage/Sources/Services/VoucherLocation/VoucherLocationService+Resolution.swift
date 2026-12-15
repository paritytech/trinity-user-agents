import Foundation
import Foundation_iOS
import Individuality

extension VoucherLocationService {
    /// Vouchers that share a ring map to one ``RecyclerKey``, which collapses their ring subscriptions.
    static func recyclers(
        positions: [CoinageKeyIndex: UncertainStorage<MembersPallet.RingPosition?>],
        voucherByIndex: [CoinageKeyIndex: Voucher]
    ) -> [CoinageKeyIndex: RecyclerKey] {
        positions.reduce(into: [:]) { recyclers, entry in
            guard case let .defined(.some(position)) = entry.value,
                  let ringIndex = position.ringIndex,
                  let voucher = voucherByIndex[entry.key]
            else { return }

            recyclers[entry.key] = RecyclerKey(exponent: voucher.exponent, index: ringIndex)
        }
    }

    /// One `scan` covers all three readings so the join sees a consistent set.
    struct RingSnapshot {
        var statuses: [RecyclerKey: UncertainStorage<MembersPallet.RingKeysStatus?>]
        var unloadedCounts: [RecyclerKey: UncertainStorage<UInt32?>]
        var aliasStates: [CoinageKeyIndex: UncertainStorage<CoinagePallet.AliasState?>]

        static let empty = RingSnapshot(statuses: [:], unloadedCounts: [:], aliasStates: [:])

        func applying(_ result: MemberStatusResult) -> RingSnapshot {
            var snapshot = self

            for update in result.ringStatusUpdates {
                snapshot.statuses[update.recycler] = .defined(update.ringKeysStatus)
            }

            for update in result.unloadedCountUpdates {
                snapshot.unloadedCounts[update.recycler] = .defined(update.unloadedCount)
            }

            for update in result.aliasUpdates {
                snapshot.aliasStates[update.index] = .defined(update.aliasState)
            }

            return snapshot
        }
    }
}

// MARK: - Resolution

extension VoucherLocationService {
    /// Each reading is three-valued: absent or `.undefined` was not delivered and leaves the voucher
    /// untouched; `.defined(nil)` was delivered empty (absent on chain or retracted by a fork).
    ///
    /// Only an alias delivered `.unloaded` proves a spend, so it outranks the position; any other alias
    /// reading leaves the position to decide, which is how a fork that retracts an unload brings the
    /// voucher back. An included voucher whose ring status has not arrived is deferred rather than guessed.
    static func resolveLocations(
        positions: [CoinageKeyIndex: UncertainStorage<MembersPallet.RingPosition?>],
        statuses: [CoinageKeyIndex: UncertainStorage<MembersPallet.RingKeysStatus?>],
        aliasStates: [CoinageKeyIndex: UncertainStorage<CoinagePallet.AliasState?>],
        keysPerPage: Int,
        observedAt: Date = .now
    ) -> [CoinageKeyIndex: Voucher.OnChainState] {
        positions.reduce(into: [:]) { resolved, entry in
            let (derivationIndex, positionEntry) = entry

            if case .defined(.some(.unloaded))? = aliasStates[derivationIndex] {
                resolved[derivationIndex] = .unloaded
                return
            }

            guard case let .defined(deliveredPosition) = positionEntry else { return }

            guard let position = deliveredPosition else {
                resolved[derivationIndex] = .unlocated
                return
            }

            guard let ringIndex = position.ringIndex else {
                resolved[derivationIndex] = .onboarding
                return
            }

            switch statuses[derivationIndex] {
            case .none,
                 .undefined?:
                return
            case .defined(.none)?:
                resolved[derivationIndex] = .onboarding
            case let .defined(.some(status))?:
                guard status.includesKey(from: position, keysPerPage: keysPerPage) else { return }
                resolved[derivationIndex] = .inRecycler(
                    Voucher.Recycler(index: ringIndex, membersCount: status.included, enteredAt: observedAt)
                )
            }
        }
    }
}

extension VoucherLocationService {
    /// A score is attached only with the unloaded count delivered and the capacity known: it drives a
    /// privacy indicator, so an absent reading must not read as "nothing unloaded".
    static func updates(
        locations: [CoinageKeyIndex: Voucher.OnChainState],
        unloadedCounts: [CoinageKeyIndex: UncertainStorage<UInt32?>],
        voucherByIndex: [CoinageKeyIndex: Voucher],
        capacities: [Int16: Int]
    ) -> [CoinageKeyIndex: VoucherLocationUpdate] {
        locations.reduce(into: [:]) { updates, entry in
            let (derivationIndex, location) = entry
            let remoteState = withUnloadedCount(location, unloadedCounts[derivationIndex] ?? .undefined)

            updates[derivationIndex] = VoucherLocationUpdate(
                derivationIndex: derivationIndex,
                remoteState: remoteState,
                recyclerFungibility: nil,
                maxRecyclerFungibility: nil
            )

            guard case let .inRecycler(recycler) = remoteState,
                  let unloaded = recycler.unloadedCount,
                  let exponent = voucherByIndex[derivationIndex]?.exponent,
                  let capacity = capacities[exponent]
            else { return }

            updates[derivationIndex] = VoucherLocationUpdate(
                derivationIndex: derivationIndex,
                remoteState: remoteState,
                recyclerFungibility: RecyclerFungibility.current(
                    included: recycler.membersCount,
                    unloaded: unloaded,
                    capacity: capacity
                ),
                maxRecyclerFungibility: RecyclerFungibility.maximum(
                    included: recycler.membersCount,
                    unloaded: unloaded,
                    capacity: capacity
                )
            )
        }
    }

    private static func withUnloadedCount(
        _ location: Voucher.OnChainState,
        _ unloadedCount: UncertainStorage<UInt32?>
    ) -> Voucher.OnChainState {
        // The pallet creates the entry on the first unload, so delivered-and-absent is a real zero.
        guard case let .inRecycler(recycler) = location,
              case let .defined(delivered) = unloadedCount
        else { return location }

        return .inRecycler(Voucher.Recycler(
            index: recycler.index,
            membersCount: recycler.membersCount,
            enteredAt: recycler.enteredAt,
            unloadedCount: delivered ?? 0
        ))
    }
}
