@file:OptIn(ExperimentalTime::class)

package io.paritytech.polkadotapp.feature_statement_store_impl.domain.slotAllocator

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.common.domain.model.CurrentTimeContext
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_people_api.domain.PeopleCollection
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.SlotPriority
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlots
import io.paritytech.polkadotapp.feature_statement_store_impl.data.repository.StatementStoreSlotAllocationRecord
import io.paritytech.polkadotapp.feature_statement_store_impl.data.repository.StatementStoreSlotAllocationRepository
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertThrows
import org.junit.Test
import kotlin.time.ExperimentalTime
import kotlin.time.Instant

class RealStatementStoreSlotRenewerCancellationTest {
    private val period = 100u
    private val chain: Chain = mockk { every { id } returns "people" }
    private val context = AllocateContext(chain, listOf(PeopleCollection.People), period)
    private val slotLoader: StatementStoreSlotLoader = mockk {
        coEvery { loadSlots(context) } returns Result.success(StatementStoreSlots(emptyList()))
    }
    private val allocationRepository: StatementStoreSlotAllocationRepository = mockk {
        coEvery { staleRows(any(), any()) } returns listOf(staleRow())
    }

    private val renewer = RealStatementStoreSlotRenewer(
        allocationRepository = allocationRepository,
        slotLoader = slotLoader,
        statementStoreOrigins = mockk(),
        extrinsicService = mockk(),
        currentTimeContext = CurrentTimeContext { Instant.fromEpochSeconds(0) },
    )

    @Test
    fun `propagates cancellation while dropping overflow rows instead of returning a failure`() {
        coEvery { allocationRepository.deleteById(any()) } throws CancellationException("teardown")

        assertThrows(CancellationException::class.java) {
            runBlocking { renewer.renew(context, priorityAccount = null) }
        }
    }

    private fun staleRow() = StatementStoreSlotAllocationRecord(
        id = 1,
        accountId = byteArrayOf(0xA).toDataByteArray(),
        seq = 0u,
        latestRenewedPeriod = period - 1u,
        since = Instant.fromEpochSeconds(0),
        priority = SlotPriority.Normal,
    )
}
