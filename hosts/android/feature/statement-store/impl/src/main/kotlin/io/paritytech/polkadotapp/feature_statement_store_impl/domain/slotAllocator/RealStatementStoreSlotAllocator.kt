@file:OptIn(ExperimentalTime::class)

package io.paritytech.polkadotapp.feature_statement_store_impl.domain.slotAllocator

import android.content.Context
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.CurrentTimeContext
import io.paritytech.polkadotapp.common.utils.coerceToUnit
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.mapErrorNotInstance
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.common.utils.progressStallReport.markRegion
import io.paritytech.polkadotapp.feature_chain_resources_api.data.api.resourcesCalls
import io.paritytech.polkadotapp.feature_chain_resources_api.data.api.setStatementStoreAccount
import io.paritytech.polkadotapp.feature_people_api.domain.PeopleCollection
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.OnExistingAllocationStrategy
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.SlotPriority
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotAllocationError
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotAllocator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotHolder
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotTag
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlots
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.findFreeSlot
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.hasSlotFor
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.takenCount
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.totalCount
import io.paritytech.polkadotapp.feature_statement_store_impl.data.repository.StatementStoreSlotAllocationRepository
import io.paritytech.polkadotapp.feature_statement_store_impl.data.signer.origins.StatementStoreOrigins
import io.paritytech.polkadotapp.feature_transactions.api.data.ExtrinsicService
import io.paritytech.polkadotapp.feature_transactions.api.data.flattenExecutionFailure
import timber.log.Timber
import javax.inject.Inject
import kotlin.time.ExperimentalTime
import io.paritytech.polkadotapp.common.R as RCommon

class RealStatementStoreSlotAllocator @Inject constructor(
    @param:ApplicationContext private val appContext: Context,
    private val extrinsicService: ExtrinsicService,
    private val statementStoreOrigins: StatementStoreOrigins,
    private val slotLoader: StatementStoreSlotLoader,
    private val contextResolver: AllocateContextResolver,
    private val knownChains: KnownChains,
    private val allocationRepository: StatementStoreSlotAllocationRepository,
    private val renewer: StatementStoreSlotRenewer,
    private val renewalLock: StatementStoreSlotRenewalLock,
    private val currentTimeContext: CurrentTimeContext,
    private val currentPeriodProvider: CurrentPeriodProvider,
) : StatementStoreSlotAllocator {
    context(diagnostics: StalenessReportCollector)
    override suspend fun allocate(
        holder: StatementStoreSlotHolder,
        strategy: OnExistingAllocationStrategy,
        priority: SlotPriority,
        tag: StatementStoreSlotTag?,
    ): Result<Unit> = diagnostics.markRegion(RCommon.string.statement_store_stall_allocating_voucher) {
        Timber.i("allocate starting; strategy=$strategy, priority=$priority, tag=${tag?.value}")

        resolveAllocateContext()
            .flatMap { context ->
                Timber.d("Resolved context: period=${context.period}, collections=${context.availableCollections}")

                renewalLock.withLock {
                    renewIfStale(context, holder.accountId).flatMap {
                        runAllocate(context, holder, strategy, priority, tag)
                    }
                }
            }
            .onFailure { Timber.e(it, "allocate failed") }
            .mapErrorNotInstance<_, StatementStoreSlotAllocationError> { StatementStoreSlotAllocationError.Unknown(it) }
    }

    override suspend fun deallocateAllSlots(target: AccountId): Result<Unit> = runCatching {
        allocationRepository.deleteAllForAccount(knownChains.people, target)
        Timber.i("deallocateAllSlots: dropped local slot rows for target")
    }
        .onFailure { Timber.e(it, "deallocateAllSlots failed") }
        .mapErrorNotInstance<_, StatementStoreSlotAllocationError> { StatementStoreSlotAllocationError.Unknown(it) }

    override fun currentPeriod(): UInt = currentPeriodProvider.current()

    override suspend fun hasCurrentAllocation(target: AccountId): Result<Boolean> = runCatching {
        val period = currentPeriodProvider.current()
        allocationRepository.hasRenewedFor(knownChains.people, target, period)
    }

    override suspend fun allocatedTargets(tag: StatementStoreSlotTag): Result<Set<AccountId>> = runCatching {
        allocationRepository.accountsWithTag(knownChains.people, tag)
    }

    override suspend fun allocationsFor(target: AccountId): Result<StatementStoreSlots> = contextResolver.resolve()
        .flatMap { slotLoader.loadSlots(it) }

    override suspend fun scheduleSlotRenewals(): Result<Unit> = runCatching {
        StatementStoreSlotRenewalWorker.schedule(appContext)
        Timber.i("scheduled periodic slot renewer")
    }

    context(diagnostics: StalenessReportCollector)
    private suspend fun resolveAllocateContext(): Result<AllocateContext> = diagnostics.markRegion(RCommon.string.stall_reading_chain_state) {
        contextResolver.resolve()
    }

    context(diagnostics: StalenessReportCollector)
    private suspend fun loadSlots(context: AllocateContext): Result<StatementStoreSlots> = diagnostics.markRegion(RCommon.string.statement_store_stall_reading_slots) {
        slotLoader.loadSlots(context)
    }

    context(diagnostics: StalenessReportCollector)
    private suspend fun renewIfStale(context: AllocateContext, target: AccountId): Result<Unit> {
        // Every stale row (not just target's) must reclaim its seq before target may take a free one,
        // otherwise a fresh allocation right after a period change can squeeze out an existing Critical slot.
        val hasStale = allocationRepository.hasAnyStale(
            chainId = context.chain.id,
            currentPeriod = context.period,
        )
        if (!hasStale) return Result.success(Unit)

        Timber.i("allocate: stale rows present; running renewer with priorityAccount=target")
        return diagnostics.markRegion(RCommon.string.statement_store_stall_renewing_vouchers) {
            renewer.renew(context, priorityAccount = target)
        }
    }

    context(diagnostics: StalenessReportCollector)
    private suspend fun runAllocate(
        context: AllocateContext,
        holder: StatementStoreSlotHolder,
        strategy: OnExistingAllocationStrategy,
        priority: SlotPriority,
        tag: StatementStoreSlotTag?,
    ): Result<Unit> {
        return loadSlots(context).flatMap { slots ->
            Timber.i("allocate: ${slots.takenCount()}/${slots.totalCount()} seqs already claimed in period ${context.period}")

            if (strategy == OnExistingAllocationStrategy.IGNORE && slots.hasSlotFor(holder.accountId)) {
                Timber.i("allocate: target already has an active slot; strategy=IGNORE — skipping")
                Result.success(Unit)
            } else {
                claimFreeSlot(context, slots, holder.accountId)
                    .mapCatching { pick -> recordAllocation(context, pick, holder, priority, tag) }
            }
        }
    }

    context(diagnostics: StalenessReportCollector)
    private suspend fun claimFreeSlot(
        context: AllocateContext,
        slots: StatementStoreSlots,
        target: AccountId,
    ): Result<SlotPick> {
        val free = slots.findFreeSlot()
            ?: return Result.failure(StatementStoreSlotAllocationError.NoAllocationAvailable(IllegalStateException("No free slot in period ${context.period}")))

        val pick = SlotPick(seq = free.slot.seq, collection = free.collection)
        return submitWithProof(context, pick, target).map { pick }
    }

    context(diagnostics: StalenessReportCollector)
    private suspend fun submitWithProof(
        context: AllocateContext,
        pick: SlotPick,
        target: AccountId,
    ): Result<Unit> = diagnostics.markRegion(RCommon.string.stall_submitting_transaction) {
        Timber.i("allocate: picked seq=${pick.seq} in ${pick.collection}; submitting")
        statementStoreOrigins.asResourcesStatementStoreSlot(context.period, pick.seq, pick.collection)
            .flatMap { origin ->
                extrinsicService.submitExtrinsicAndAwaitExecution(context.chain, origin) {
                    resourcesCalls.setStatementStoreAccount(context.period, pick.seq, target)
                }
                    .flattenExecutionFailure()
                    .coerceToUnit()
            }
    }

    private suspend fun recordAllocation(
        context: AllocateContext,
        pick: SlotPick,
        holder: StatementStoreSlotHolder,
        priority: SlotPriority,
        tag: StatementStoreSlotTag?,
    ) {
        allocationRepository.insert(
            chainId = context.chain.id,
            collection = pick.collection,
            holder = holder,
            seq = pick.seq,
            latestRenewedPeriod = context.period,
            since = currentTimeContext.currentTime(),
            priority = priority,
            tag = tag,
        )
        Timber.i("allocate: extrinsic executed for seq=${pick.seq} in ${pick.collection}; DB delta applied")
    }
}

private class SlotPick(val seq: UInt, val collection: PeopleCollection)
