package io.paritytech.polkadotapp.feature_sso_impl.domain.pairRequest

import io.mockk.mockk
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_chain_resources_api.domain.slotAllocator.NoFreeStmtStoreSlotsException
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementSlotsForCollection
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlot
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotAllocator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlots
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.PairHostException
import uniffi.truapi.PairHostOutcome

class PairRequestInteractorTest {
    /** The device limit screen says how many devices the wallet can pair, which the core's failure does not carry. */
    @Test
    fun `a pairing that finds no free slot fails with the number of slots the wallet has`() = runTest {
        val threeSlots = StatementSlotsForCollection(mockk(), List(3) { StatementStoreSlot.Free(it.toUInt()) })
        // mockk cannot stub a suspend function of an interface that has a function with a context parameter.
        val slotAllocator = object : StatementStoreSlotAllocator by mockk() {
            override suspend fun allocations() = Result.success(StatementStoreSlots(listOf(threeSlots)))
        }
        val noFreeSlot = Result.failure<PairHostOutcome>(PairHostException.NoFreeSlot())

        val failure = pairingThatEndsWith(noFreeSlot, slotAllocator).exceptionOrNull()

        assertEquals(3, (failure as NoFreeStmtStoreSlotsException).totalSlots)
    }

    /** Only a full slot table leads to the device limit screen, so every other failure reaches the sheet as it is. */
    @Test
    fun `any other failure is the core's own`() = runTest {
        val unanswered = Result.failure<PairHostOutcome>(PairHostException.Unanswered("the wallet did not answer"))

        assertEquals(unanswered, pairingThatEndsWith(unanswered))
    }

    private suspend fun pairingThatEndsWith(
        result: Result<PairHostOutcome>,
        slotAllocator: StatementStoreSlotAllocator = mockk(),
    ): Result<PairHostOutcome> {
        val interactor = PairRequestInteractor(pairedHostsThatPair { result }, slotAllocator)

        return with(StalenessReportCollector.NoOp) {
            interactor.pair("polkadotapp://pair?handshake=0x01") { true }
        }
    }
}
