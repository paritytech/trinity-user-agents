import Foundation
import BandersnatchApi
import Foundation_iOS
import SubstrateSdk
import SubstrateStorageSubscription
import Individuality
import StructuredConcurrency
import Operation_iOS
import SDKLogger
import AsyncExtensions
import CommonService
import OperationExt

/// Keeps every tracked voucher's on-chain location current in two subscription phases: member positions
/// first, then the ring readings and alias rows those positions call for, joined by a pure resolver.
public final class VoucherLocationService: BaseSyncService {
    let instanceId: CoinageInstanceId
    private let databaseFactory: any DatabaseDependencyFactoring
    private let chainReader: any VoucherLocationChainReading
    private let ringCapacityProvider: any RingCapacityProviding
    private let voucherKeyFactory: any VoucherKeyDeriving

    private var localVouchersMonitoringTask: Task<Void, Error>?
    private var voucherStatusSubscriptionTask: Task<Void, Error>?

    init(
        instanceId: CoinageInstanceId,
        databaseFactory: any DatabaseDependencyFactoring,
        chainReader: any VoucherLocationChainReading,
        ringCapacityProvider: any RingCapacityProviding,
        voucherKeyFactory: any VoucherKeyDeriving,
        logger: any SDKLoggerProtocol
    ) {
        self.instanceId = instanceId
        self.databaseFactory = databaseFactory
        self.chainReader = chainReader
        self.ringCapacityProvider = ringCapacityProvider
        self.voucherKeyFactory = voucherKeyFactory
        super.init(logger: logger)
    }

    deinit {
        stopSyncUp()
    }

    override public func performSyncUp() {
        localVouchersMonitoringTask = Task { [weak self] in
            guard let self else { return }

            let stream = databaseFactory.makeTrackedVoucherSnapshotStream()
                .map { TrackedSet($0.filter(\.shouldTrackOnchain)) }
                // A restore clears enteredAt; resubscribe so its next confirmation starts a new timer. A
                // payment starting changes which vouchers may be judged from their alias.
                .removeDuplicates { $0.fingerprint == $1.fingerprint }

            for try await tracked in stream {
                voucherStatusSubscriptionTask?.cancel()

                guard !tracked.vouchers.isEmpty else {
                    logger.debug("Voucher sync stopped")
                    continue
                }
                try Task.checkCancellation()

                logger.debug("Voucher sync started: \(tracked.vouchers.count)")
                startLocationSync(for: tracked)
            }
        }
    }

    override public func stopSyncUp() {
        localVouchersMonitoringTask?.cancel()
        voucherStatusSubscriptionTask?.cancel()
    }
}

// MARK: - Tracked set

extension VoucherLocationService {
    struct TrackedSet {
        struct Fingerprint: Equatable {
            let enteredAt: Date?
            let aliasNotUsed: Bool
        }

        let vouchers: [Voucher]
        let aliasNotUsed: Set<CoinageKeyIndex>

        init(_ tracked: [TrackedVoucher]) {
            vouchers = tracked.map(\.voucher)
            aliasNotUsed = Set(tracked.filter(\.aliasNotUsed).map(\.voucher.derivationIndex))
        }

        var fingerprint: [PublicKey: Fingerprint] {
            Dictionary(
                vouchers.map {
                    ($0.publicKey, Fingerprint(
                        enteredAt: $0.recycler?.enteredAt,
                        aliasNotUsed: aliasNotUsed.contains($0.derivationIndex)
                    ))
                },
                uniquingKeysWith: { first, _ in first }
            )
        }
    }
}

extension VoucherLocationService {
    private func startLocationSync(for tracked: TrackedSet) {
        voucherStatusSubscriptionTask = Task { [weak self] in
            do {
                try await self?.runLocationPipeline(for: tracked)
            } catch {
                // Superseded by a newer tracked-voucher set: whatever the pipeline threw on the way out,
                // an operation cancelled underneath it included, is not a failure.
                guard !Task.isCancelled else { return }
                self?.logger.error("Voucher sync failed during monitoring: \(error)")
            }
        }
    }

    private func runLocationPipeline(for tracked: TrackedSet) async throws {
        let vouchers = tracked.vouchers
        let memberReqs = try memberRequests(vouchers)
        guard !memberReqs.isEmpty else { return }

        // Page size and capacities are chain config, so they are read once per run, not per emission.
        let keysPerPage = try await chainReader.ringKeysPageSize()
        let capacities = try await ringCapacityProvider.capacities(
            for: Set(vouchers.map(\.exponent))
        )

        // One key-manager walk per voucher per run, not per position change.
        let aliases = aliases(for: tracked)

        let resolvedStream = positionsStream(requests: memberReqs, vouchers: vouchers)
            .flatMapLatest { [weak self] positions -> AnyAsyncSequence<[CoinageKeyIndex: VoucherLocationUpdate]> in
                guard let self else {
                    return AsyncEmptySequence().eraseToAnyAsyncSequence()
                }
                return resolvedLocationsStream(
                    positions: positions,
                    vouchers: vouchers,
                    aliases: aliases,
                    capacities: capacities,
                    keysPerPage: keysPerPage
                )
            }
            .removeDuplicates { $0 == $1 }

        for try await updates in resolvedStream {
            try Task.checkCancellation()
            try await write(updates)
        }
    }

    private func positionsStream(
        requests: [BatchStorageSubscriptionRequest],
        vouchers: [Voucher]
    ) -> AnyAsyncSequence<[CoinageKeyIndex: UncertainStorage<MembersPallet.RingPosition?>]> {
        let indexByPublicKey = Dictionary(
            vouchers.map { ($0.publicKey, $0.derivationIndex) },
            uniquingKeysWith: { first, _ in first }
        )

        return chainReader.subscribe(requests)
            .scan([CoinageKeyIndex: UncertainStorage<MembersPallet.RingPosition?>]()) { positions, result in
                var positions = positions
                for update in result.ringPositionUpdates {
                    guard let index = indexByPublicKey[update.publicKey] else { continue }
                    // A delivered empty reading is `.defined(nil)` (retraction), distinct from a key the
                    // subscription has not reported yet, which stays absent.
                    positions[index] = .defined(update.ringPosition)
                }
                return positions
            }
            .eraseToAnyAsyncSequence()
    }

    /// With no voucher placed in a ring yet there is nothing to subscribe, so the onboarding-only
    /// resolution is emitted once for its writes to happen.
    private func resolvedLocationsStream(
        positions: [CoinageKeyIndex: UncertainStorage<MembersPallet.RingPosition?>],
        vouchers: [Voucher],
        aliases: [CoinageKeyIndex: Data],
        capacities: [Int16: Int],
        keysPerPage: Int
    ) -> AnyAsyncSequence<[CoinageKeyIndex: VoucherLocationUpdate]> {
        let voucherByIndex = Dictionary(uniqueKeysWithValues: vouchers.map { ($0.derivationIndex, $0) })
        let recyclers = Self.recyclers(positions: positions, voucherByIndex: voucherByIndex)
        let requests = ringRequests(for: recyclers, aliases: aliases)

        guard !requests.isEmpty else {
            let resolved = Self.resolveLocations(
                positions: positions,
                statuses: [:],
                aliasStates: [:],
                keysPerPage: keysPerPage
            )
            return AsyncJustSequence(Self.updates(
                locations: resolved,
                unloadedCounts: [:],
                voucherByIndex: voucherByIndex,
                capacities: capacities
            )).eraseToAnyAsyncSequence()
        }

        return chainReader.subscribe(requests)
            .scan(RingSnapshot.empty) { snapshot, result in
                snapshot.applying(result)
            }
            .map { snapshot in
                // Ring readings are shared per ring; the resolver wants them per voucher.
                let statuses = recyclers.compactMapValues { snapshot.statuses[$0] }
                let unloadedCounts = recyclers.compactMapValues { snapshot.unloadedCounts[$0] }

                return Self.updates(
                    locations: Self.resolveLocations(
                        positions: positions,
                        statuses: statuses,
                        aliasStates: snapshot.aliasStates,
                        keysPerPage: keysPerPage
                    ),
                    unloadedCounts: unloadedCounts,
                    voucherByIndex: voucherByIndex,
                    capacities: capacities
                )
            }
            .eraseToAnyAsyncSequence()
    }

    /// A derivation that fails leaves that voucher resolved from its position alone, not the run failed.
    private func aliases(for tracked: TrackedSet) -> [CoinageKeyIndex: Data] {
        tracked.aliasNotUsed.reduce(into: [:]) { aliases, index in
            do {
                aliases[index] = try voucherKeyFactory.alias(for: index)
            } catch {
                logger.error("Voucher alias derivation failed for \(index): \(error)")
            }
        }
    }
}

// MARK: - Persistence

private extension VoucherLocationService {
    func write(_ updates: [CoinageKeyIndex: VoucherLocationUpdate]) async throws {
        guard !updates.isEmpty else { return }

        let values = Array(updates.values)

        try await databaseFactory.makeVoucherLocationRepository()
            .saveOperation({ values }, { [] })
            .asyncExecute()
        logger.debug("Updated \(values.count) voucher locations via subscription")
    }
}
