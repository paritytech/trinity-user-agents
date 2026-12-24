package io.paritytech.polkadotapp.feature_coinage_impl.domain.service

import io.paritytech.polkadotapp.bandersnatch_crypto.BandersnatchPublicKey
import io.paritytech.polkadotapp.bandersnatch_crypto.aliasInContext
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.ChainId
import io.paritytech.polkadotapp.common.data.cache.CacheableDataConsistency
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.utils.exponentialRetryDelay
import io.paritytech.polkadotapp.common.utils.getOrEmpty
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.mapToSet
import io.paritytech.polkadotapp.common.utils.resubscribingOnFailure
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.CoinageInstanceId
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.RecyclerIndex
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.RecyclerKey
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.RecyclerVoucher
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.toRecyclerKey
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.toRingCollectionId
import io.paritytech.polkadotapp.feature_coinage_api.domain.transaction.CoinageTransactionService
import io.paritytech.polkadotapp.feature_coinage_api.domain.transaction.model.CoinageAssetStates
import io.paritytech.polkadotapp.feature_coinage_api.domain.transaction.model.OwnAsset
import io.paritytech.polkadotapp.feature_coinage_impl.data.config.CoinageInstanceIdProvider
import io.paritytech.polkadotapp.feature_coinage_impl.data.derivation.VoucherRingDerivation
import io.paritytech.polkadotapp.feature_coinage_impl.data.repository.VoucherRecyclerUpdate
import io.paritytech.polkadotapp.feature_coinage_impl.data.repository.VoucherRepository
import io.paritytech.polkadotapp.feature_coinage_impl.data.signer.context.CoinageSigningContextProvider
import io.paritytech.polkadotapp.feature_coinage_impl.data.transaction.RecyclerAliasKey
import io.paritytech.polkadotapp.feature_coinage_impl.domain.recycling.RecyclerFungibilityCalculator
import io.paritytech.polkadotapp.feature_coinage_impl.domain.recycling.RingCapacityProvider
import io.paritytech.polkadotapp.feature_members_api.data.model.RingCollectionId
import io.paritytech.polkadotapp.feature_members_api.data.model.RingCollectionIdWithIndex
import io.paritytech.polkadotapp.feature_members_api.data.model.RingPosition
import io.paritytech.polkadotapp.feature_members_api.data.model.RingStatus
import io.paritytech.polkadotapp.feature_members_api.data.model.includedOrNull
import io.paritytech.polkadotapp.feature_members_api.data.model.includesKey
import io.paritytech.polkadotapp.feature_members_api.data.repository.MembersRepository
import io.paritytech.polkadotapp.feature_tokens_api.di.DigitalDollarChainAssetProvider
import io.paritytech.polkadotapp.feature_tokens_api.domain.ChainAssetProvider
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.distinctUntilChangedBy
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.shareIn
import javax.inject.Inject
import kotlin.collections.component1
import kotlin.collections.component2
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

private typealias VoucherKey = Pair<RingCollectionId, BandersnatchPublicKey>
private typealias VoucherPositions = Map<VoucherKey, RingPosition?>
private typealias RingStatuses = Map<RingCollectionIdWithIndex, RingStatus?>
private typealias UnloadedCounts = Map<RecyclerKey, Int>

internal val READ_RESUBSCRIBE_DELAY = exponentialRetryDelay(initialDelay = 1.seconds, maxDelay = 1.minutes)

class VoucherLocationService @Inject constructor(
    @param:DigitalDollarChainAssetProvider private val chainAssetProvider: ChainAssetProvider,
    private val voucherRepository: VoucherRepository,
    private val membersRepository: MembersRepository,
    private val coinageInstanceIdProvider: CoinageInstanceIdProvider,
    private val ringCapacityProvider: RingCapacityProvider,
    private val timeProvider: TimeProvider,
    private val transactionService: CoinageTransactionService,
    private val voucherRingDerivation: VoucherRingDerivation,
    private val coinageSigningContextProvider: CoinageSigningContextProvider,
) {
    context(scope: ComputationalScope)
    fun start() {
        val chainId = chainAssetProvider.chainId()
        val locatedVouchers = subscribeLocatedVouchers(chainId).shareIn(scope, SharingStarted.Eagerly, replay = 1)

        locatedVouchers
            .flatMapLatest { located ->
                // Both reads are keyed by the same rings, so they are combined rather than nested: a change
                // in how full a ring is must not tear down the unloaded-count subscription, or the other way
                // round.
                combine(
                    subscribeRingStatusesFor(chainId, located.positions),
                    subscribeUnloadedCountsFor(chainId, located),
                ) { statuses, unloadedCounts -> RingReadings(located, statuses, unloadedCounts) }
            }
            .onEach { readings -> voucherRepository.updateRecyclerState(readings.resolveRecyclerState(chainId)) }
            .launchIn(scope)

        locatedVouchers
            .flatMapLatest { located -> subscribeAliasUnloadedFor(chainId, located) }
            .onEach { aliasUnloaded -> voucherRepository.updateAliasUnloaded(aliasUnloaded) }
            .launchIn(scope)
    }

    private fun subscribeLocatedVouchers(chainId: ChainId): Flow<LocatedVouchers> {
        // Every voucher, not just the ones outside a recycler: a ring keeps filling after a voucher lands
        // in it, and the member count is what the strategies read to decide when it may be spent.
        return voucherRepository.subscribeAllVouchers()
            .filter { it.isNotEmpty() }
            .distinctUntilChangedBy { vouchers ->
                vouchers.mapToSet { it.ringVrfPublicKey to (it.location as? RecyclerVoucher.Location.InRecycler)?.enteredAt }
            }
            .flatMapLatest { vouchers ->
                val instanceId = coinageInstanceIdProvider.instanceId()
                    .getOrElse { return@flatMapLatest flowOf(Result.failure(it)) }
                val keys = vouchers.map { it.recyclerValue.toRingCollectionId(instanceId) to it.ringVrfPublicKey }

                membersRepository.subscribeMembers(
                    chainId = chainId,
                    keys = keys,
                    consistency = CacheableDataConsistency.CONSISTENT_WITH_REMOTE,
                )
                    .map { result ->
                        result.map { positions ->
                            LocatedVouchers(instanceId, positions, vouchers.associateBy { it.ringVrfPublicKey })
                        }
                    }
            }
            .map { it.logFailure("Can't fetch location for vouchers").getOrNull() }
            .filterNotNull()
    }

    /** Null on a failed read: an empty map is the real answer "no ring holds any of these vouchers". */
    private fun subscribeRingStatusesFor(
        chainId: ChainId,
        positions: VoucherPositions,
    ): Flow<RingStatuses?> {
        val ringKeys = positions.distinctRingStatusKeys()

        return membersRepository.subscribeRingStatuses(chainId, ringKeys)
            .resubscribingOnFailure(READ_RESUBSCRIBE_DELAY)
            .map { it.logFailure("Can't fetch ring statuses for voucher locations").getOrNull() }
    }

    /**
     * Null on a failed read, never an empty map.
     *
     * The repository fills in a zero for every key the runtime holds no entry for, so within a *successful*
     * response an absent recycler genuinely has nothing unloaded. A failure says nothing at all, and
     * treating it as zero would report every ring as untouched — inflating the privacy on screen and, worse,
     * freezing an inflated maximum if the failure happened to land on a voucher's first tick in a ring.
     */
    private fun subscribeUnloadedCountsFor(
        chainId: ChainId,
        located: LocatedVouchers,
    ): Flow<UnloadedCounts?> {
        // Deduplicated per ring: the positions are per voucher, and many vouchers share one recycler.
        val recyclerKeys = located.positions.distinctRingStatusKeys().map { it.toRecyclerKey() }
        return voucherRepository.subscribeUnloadedCounts(chainId, located.instanceId, recyclerKeys)
            .resubscribingOnFailure(READ_RESUBSCRIBE_DELAY)
            .map { it.logFailure("Can't fetch unloaded counts for recyclers").getOrNull() }
    }

    private fun subscribeAliasUnloadedFor(
        chainId: ChainId,
        located: LocatedVouchers,
    ): Flow<Map<BandersnatchPublicKey, Boolean>> {
        return transactionService.subscribeAssetStates()
            .map { states -> located.freeVouchersWithRecyclerIndex(states) }
            .distinctUntilChanged()
            .flatMapLatest { vouchers -> subscribeAliasUnloaded(chainId, located.instanceId, vouchers) }
    }

    private suspend fun subscribeAliasUnloaded(
        chainId: ChainId,
        instanceId: CoinageInstanceId,
        vouchers: List<VoucherWithRecyclerIndex>,
    ): Flow<Map<BandersnatchPublicKey, Boolean>> {
        if (vouchers.isEmpty()) return flowOf(emptyMap())

        val owners = aliasKeysOf(vouchers)
            .logFailure("Can't derive aliases for vouchers")
            .getOrElse { return emptyFlow() }

        return voucherRepository.subscribeAliasUnloaded(chainId, instanceId, owners.keys.toList())
            .resubscribingOnFailure(READ_RESUBSCRIBE_DELAY)
            .mapNotNull { result ->
                result.logFailure("Can't fetch alias states for vouchers").getOrNull()
                    ?.mapKeys { (key, _) -> owners.getValue(key) }
            }
    }

    private suspend fun aliasKeysOf(
        vouchers: List<VoucherWithRecyclerIndex>,
    ): Result<Map<RecyclerAliasKey, BandersnatchPublicKey>> = runCancellableCatching {
        val context = coinageSigningContextProvider.recyclerVouchersContext()
        val entropies = voucherRingDerivation.deriveBandersnatchBatch(vouchers.map { it.voucher.ringVrfKeyIndex })

        vouchers.zip(entropies) { (voucher, recyclerIndex), entropy ->
            val key = RecyclerAliasKey(
                valueExponent = voucher.recyclerValue.value.toBigInteger(),
                recyclerIndex = recyclerIndex.value,
                alias = entropy.aliasInContext(context).value.toDataByteArray(),
            )
            key to voucher.ringVrfPublicKey
        }.toMap()
    }

    private fun LocatedVouchers.freeVouchersWithRecyclerIndex(
        states: CoinageAssetStates,
    ): List<VoucherWithRecyclerIndex> {
        return positions.mapNotNull { (voucherKey, position) ->
            val included = position?.includedOrNull() ?: return@mapNotNull null
            val voucher = vouchers[voucherKey.second] ?: return@mapNotNull null
            val isFree = states.getAssetStateOf(OwnAsset.Voucher(voucher.ringVrfKeyIndex)).isFree

            VoucherWithRecyclerIndex(voucher, included.ringIndex).takeIf { isFree }
        }
    }

    private fun VoucherPositions.distinctRingStatusKeys(): List<RingCollectionIdWithIndex> {
        return entries
            .mapNotNull { (voucherKey, ringPosition) ->
                val included = ringPosition?.includedOrNull() ?: return@mapNotNull null
                val ringCollectionId = voucherKey.first
                ringCollectionId to included.ringIndex
            }
            .distinct()
    }

    private suspend fun RingReadings.resolveRecyclerState(
        chainId: ChainId
    ): Map<BandersnatchPublicKey, VoucherRecyclerUpdate> {
        // Nothing can be judged included without it, so a failed read writes nothing at all — unlike a
        // failed fungibility read, which still lets the location through.
        val keysPerPage = membersRepository.getRingKeysPageSize(chainId)
            .logFailure("Can't fetch ring keys page size for voucher locations")
            .getOrNull()
            ?: return emptyMap()

        val vouchers = ringStatuses?.let { resolveVouchersInRecycler(it, keysPerPage) }.orEmpty()
        if (vouchers.isEmpty()) return emptyMap()

        val capacities = ringCapacityProvider.capacitiesFor(vouchers.mapToSet { it.recyclerKey.exponent })
            .logFailure("Can't fetch ring capacities for voucher fungibility")
            .getOrEmpty()

        return vouchers.associate { voucher ->
            val capacity = capacities[voucher.recyclerKey.exponent]
            val unloaded = voucher.location.recyclerUnloaded
            val included = voucher.location.recyclerMembers

            // A fungibility computed from a guessed input would read to the user as privacy they do not have.
            val readable = capacity != null && unloaded != null

            voucher.publicKey to VoucherRecyclerUpdate(
                location = voucher.location,
                recyclerFungibility = if (readable) {
                    RecyclerFungibilityCalculator.fungibility(capacity, included, unloaded)
                } else {
                    null
                },
                maxRecyclerFungibility = if (readable) {
                    RecyclerFungibilityCalculator.maxFungibility(capacity, included, unloaded)
                } else {
                    null
                },
            )
        }
    }

    private fun RingReadings.resolveVouchersInRecycler(
        ringStatuses: RingStatuses,
        keysPerPage: Int,
    ): List<VoucherInRecycler> {
        return located.positions.mapNotNull { (voucherKey, voucherPosition) ->
            val position = voucherPosition?.includedOrNull() ?: return@mapNotNull null
            val ringStatusKey = voucherKey.first to position.ringIndex
            val ringStatus = ringStatuses[ringStatusKey] ?: return@mapNotNull null

            if (!ringStatus.includesKey(position, keysPerPage)) return@mapNotNull null

            val recyclerKey = ringStatusKey.toRecyclerKey()
            VoucherInRecycler(
                publicKey = voucherKey.second,
                recyclerKey = recyclerKey,
                // included, not total: a proof only verifies against the keys baked into the ring root, so
                // that is the set this voucher actually hides in.
                location = RecyclerVoucher.Location.InRecycler(
                    recyclerIndex = position.ringIndex,
                    recyclerMembers = ringStatus.included,
                    enteredAt = timeProvider.now(),
                    recyclerUnloaded = unloadedCounts?.let { it[recyclerKey] ?: 0 },
                ),
            )
        }
    }

    /** Positions carry the instance id along because the coinage-pallet reads are keyed by it directly. */
    private class LocatedVouchers(
        val instanceId: CoinageInstanceId,
        val positions: VoucherPositions,
        val vouchers: Map<BandersnatchPublicKey, RecyclerVoucher>,
    )

    private class RingReadings(
        val located: LocatedVouchers,
        /** Null when the ring-status read failed — see [subscribeRingStatusesFor]. */
        val ringStatuses: RingStatuses?,
        /** Null when the unloaded-count read failed — see [subscribeUnloadedCountsFor]. */
        val unloadedCounts: UnloadedCounts?,
    )

    private data class VoucherWithRecyclerIndex(
        val voucher: RecyclerVoucher,
        val recyclerIndex: RecyclerIndex,
    )

    private class VoucherInRecycler(
        val publicKey: BandersnatchPublicKey,
        val recyclerKey: RecyclerKey,
        val location: RecyclerVoucher.Location.InRecycler,
    )
}
