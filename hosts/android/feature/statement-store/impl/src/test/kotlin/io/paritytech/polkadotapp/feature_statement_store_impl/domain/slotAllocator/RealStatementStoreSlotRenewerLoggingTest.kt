@file:OptIn(ExperimentalTime::class)

package io.paritytech.polkadotapp.feature_statement_store_impl.domain.slotAllocator

import android.util.Log
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.common.domain.model.CurrentTimeContext
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_people_api.domain.PeopleCollection
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.SlotPriority
import io.paritytech.polkadotapp.feature_statement_store_impl.data.repository.StatementStoreSlotAllocationRecord
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Before
import org.junit.Test
import timber.log.Timber
import kotlin.time.ExperimentalTime
import kotlin.time.Instant

class RealStatementStoreSlotRenewerLoggingTest {
    private val period = 100u
    private val chain: Chain = mockk { every { id } returns "people" }
    private val context = AllocateContext(chain, listOf(PeopleCollection.People), period)
    private val slotLoader: StatementStoreSlotLoader = mockk()

    private val renewer = RealStatementStoreSlotRenewer(
        allocationRepository = mockk {
            coEvery { staleRows(any(), any()) } returns listOf(staleRow())
        },
        slotLoader = slotLoader,
        statementStoreOrigins = mockk(),
        extrinsicService = mockk(),
        currentTimeContext = CurrentTimeContext { Instant.fromEpochSeconds(0) },
    )

    private val errorLogs = mutableListOf<Pair<String, Throwable?>>()
    private val tree = object : Timber.Tree() {
        override fun log(priority: Int, tag: String?, message: String, t: Throwable?) {
            if (priority == Log.ERROR) errorLogs += message.lines().first() to t
        }
    }

    @Before
    fun setUp() = Timber.plant(tree)

    @After
    fun tearDown() = Timber.uproot(tree)

    @Test
    fun `propagates cancellation without an error log when the renewal is cancelled`() {
        coEvery { slotLoader.loadSlots(context) } returns Result.failure(CancellationException("teardown"))

        assertThrows(CancellationException::class.java) {
            runBlocking { renewer.renew(context, priorityAccount = null) }
        }
        assertEquals(emptyList<Pair<String, Throwable?>>(), errorLogs)
    }

    @Test
    fun `logs an error when the renewal fails`() = runBlocking<Unit> {
        val failure = IllegalStateException("rpc down")
        coEvery { slotLoader.loadSlots(context) } returns Result.failure(failure)

        renewer.renew(context, priorityAccount = null)

        assertEquals(listOf("renewer failed (period=$period)" to failure), errorLogs)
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
