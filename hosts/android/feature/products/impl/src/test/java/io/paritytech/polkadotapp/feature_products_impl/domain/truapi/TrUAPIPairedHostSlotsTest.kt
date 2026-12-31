package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.ChainId
import io.paritytech.polkadotapp.chains.multiNetwork.connection.RealChainConnectionRefCounter
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.OnExistingAllocationStrategy
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.SlotPriority
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotAllocationError
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotAllocator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotHolder
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.assertFailureOf
import io.paritytech.polkadotapp.test_shared.pairedDesktop
import io.paritytech.polkadotapp.test_shared.thenSuspend
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import org.mockito.Mockito
import org.mockito.Mockito.verify
import org.mockito.stubbing.OngoingStubbing
import uniffi.truapi.PairedHostSlotException

class TrUAPIPairedHostSlotsTest {
    private val peer = pairedDesktop().peer
    private val account = peer.statementAccountId.intoAccountId()

    // mockk cannot stub a function that takes a context parameter.
    private val allocator = Mockito.mock(StatementStoreSlotAllocator::class.java)
    private val connections = RealChainConnectionRefCounter()
    private val knownChains = KnownChains(people = "people", assetHub = "assetHub", bulletIn = "bulletin")
    private val slots = TrUAPIPairedHostSlots(allocator, PendingHostPairing(), connections, knownChains)

    @Test
    fun `a host with no slot gets one of its own at the priority of the user's own devices`() = runBlocking<Unit> {
        withAllocation().thenReturn(Result.success(Unit))

        slots.allocate(peer)

        verifyAllocated(OnExistingAllocationStrategy.INCREASE)
    }

    @Test
    fun `a host with a slot on record keeps that one and is given no second`() = runBlocking<Unit> {
        withAllocation(existing = setOf(account)).thenReturn(Result.success(Unit))

        slots.allocate(peer)

        verifyAllocated(OnExistingAllocationStrategy.IGNORE)
    }

    @Test
    fun `the people chain is connected while the slot is allocated and let go after`() = runBlocking<Unit> {
        suspend fun connectedChains() = listOf(knownChains.people, knownChains.assetHub, knownChains.bulletIn)
            .filter { connections.shouldConnectionBeEnabled(it).first() }

        var connectedWhileAllocating = emptyList<ChainId>()
        withAllocation().thenSuspend {
            connectedWhileAllocating = connectedChains()
            Result.success(Unit)
        }

        slots.allocate(peer)

        assertEquals(listOf(knownChains.people) to emptyList<ChainId>(), connectedWhileAllocating to connectedChains())
    }

    @Test
    fun `a full slot table is reported as no free slot`() = runBlocking<Unit> {
        val tableFull = StatementStoreSlotAllocationError.NoAllocationAvailable(IllegalStateException("table full"))
        withAllocation().thenReturn(Result.failure(tableFull))

        val result = runCatching { slots.allocate(peer) }

        assertFailureOf<PairedHostSlotException.NoFreeSlot>(result)
    }

    @Test
    fun `any other allocation failure is not reported as a full slot table`() = runBlocking<Unit> {
        val unreachable = StatementStoreSlotAllocationError.Unknown(IllegalStateException("chain unreachable"))
        withAllocation().thenReturn(Result.failure(unreachable))

        val result = runCatching { slots.allocate(peer) }

        assertFailureOf<PairedHostSlotException.Failed>(result)
    }

    @Test
    fun `a removed host gives its slots back`() = runBlocking<Unit> {
        whenever(allocator.deallocateAllSlots(account, PAIRED_HOST_SLOT_TAG)).thenReturn(Result.success(Unit))

        slots.release(peer)

        verify(allocator).deallocateAllSlots(account, PAIRED_HOST_SLOT_TAG)
    }

    private suspend fun withAllocation(existing: Set<AccountId> = emptySet()): OngoingStubbing<Result<Unit>> {
        whenever(allocator.allocatedTargets(PAIRED_HOST_SLOT_TAG)).thenReturn(Result.success(existing))
        return whenever(with(any<StalenessReportCollector>()) { allocator.allocate(any(), any(), any(), any()) })
    }

    private suspend fun verifyAllocated(strategy: OnExistingAllocationStrategy) = with(StalenessReportCollector.NoOp) {
        verify(allocator).allocate(
            StatementStoreSlotHolder.Remote(account),
            strategy,
            SlotPriority.High,
            PAIRED_HOST_SLOT_TAG,
        )
    }
}
