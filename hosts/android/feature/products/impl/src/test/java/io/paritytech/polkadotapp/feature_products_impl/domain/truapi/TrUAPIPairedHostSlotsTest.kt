package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.ChainId
import io.paritytech.polkadotapp.chains.multiNetwork.connection.ChainConnectionRefCounter
import io.paritytech.polkadotapp.chains.multiNetwork.connection.EnabledChainConnectionReference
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
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.mockito.Mockito
import org.mockito.Mockito.verify
import uniffi.truapi.PairedHostSlotException

class TrUAPIPairedHostSlotsTest {
    private val peer = pairedDesktop().peer
    private val account = peer.statementAccountId.intoAccountId()

    // mockk cannot stub a function that takes a context parameter.
    private val allocator = Mockito.mock(StatementStoreSlotAllocator::class.java)
    private val connected = mutableSetOf<ChainId>()
    private val connection = mockk<EnabledChainConnectionReference> {
        coEvery { release() } answers { connected.clear() }
    }
    private val connections = mockk<ChainConnectionRefCounter> {
        coEvery { requestConnectionEnabled(any<Set<ChainId>>(), any()) } answers {
            connected += firstArg<Set<ChainId>>()
            connection
        }
    }
    private val knownChains = KnownChains(people = "people", assetHub = "assetHub", bulletIn = "bulletin")
    private val slots = TrUAPIPairedHostSlots(allocator, PendingHostPairing(), connections, knownChains)

    @Test
    fun `a host with no slot gets one of its own at the priority of the user's own devices`() = runTest {
        withSlotOnRecordFor(emptySet())
        withAllocationEnding(Result.success(Unit))

        slots.allocate(peer)

        verifyAllocated(OnExistingAllocationStrategy.INCREASE)
    }

    @Test
    fun `a host with a slot on record keeps that one and is given no second`() = runTest {
        withSlotOnRecordFor(setOf(account))
        withAllocationEnding(Result.success(Unit))

        slots.allocate(peer)

        verifyAllocated(OnExistingAllocationStrategy.IGNORE)
    }

    @Test
    fun `the people chain is connected while the slot is allocated and let go after`() = runTest {
        withSlotOnRecordFor(emptySet())
        var connectedWhileAllocating = emptySet<ChainId>()
        whenever(with(any<StalenessReportCollector>()) { allocator.allocate(any(), any(), any(), any()) })
            .thenAnswer {
                connectedWhileAllocating = connected.toSet()
                Result.success(Unit)
            }

        slots.allocate(peer)

        assertEquals(setOf("people") to emptySet<ChainId>(), connectedWhileAllocating to connected)
    }

    @Test
    fun `a full slot table is reported as no free slot`() = runTest {
        withSlotOnRecordFor(emptySet())
        val tableFull = StatementStoreSlotAllocationError.NoAllocationAvailable(IllegalStateException("table full"))
        withAllocationEnding(Result.failure(tableFull))

        val result = runCatching { slots.allocate(peer) }

        assertFailureOf<PairedHostSlotException.NoFreeSlot>(result)
    }

    @Test
    fun `any other allocation failure is not reported as a full slot table`() = runTest {
        withSlotOnRecordFor(emptySet())
        val unreachable = StatementStoreSlotAllocationError.Unknown(IllegalStateException("chain unreachable"))
        withAllocationEnding(Result.failure(unreachable))

        val result = runCatching { slots.allocate(peer) }

        assertFailureOf<PairedHostSlotException.Failed>(result)
    }

    @Test
    fun `a removed host gives its slots back`() = runTest {
        whenever(allocator.deallocateAllSlots(account, PAIRED_HOST_SLOT_TAG)).thenReturn(Result.success(Unit))

        slots.release(peer)

        verify(allocator).deallocateAllSlots(account, PAIRED_HOST_SLOT_TAG)
    }

    private suspend fun withSlotOnRecordFor(hosts: Set<AccountId>) {
        whenever(allocator.allocatedTargets(PAIRED_HOST_SLOT_TAG)).thenReturn(Result.success(hosts))
    }

    private suspend fun verifyAllocated(strategy: OnExistingAllocationStrategy) = with(StalenessReportCollector.NoOp) {
        verify(allocator).allocate(
            StatementStoreSlotHolder.Remote(account),
            strategy,
            SlotPriority.High,
            PAIRED_HOST_SLOT_TAG,
        )
    }

    private suspend fun withAllocationEnding(result: Result<Unit>) {
        whenever(with(any<StalenessReportCollector>()) { allocator.allocate(any(), any(), any(), any()) })
            .thenReturn(result)
    }
}
