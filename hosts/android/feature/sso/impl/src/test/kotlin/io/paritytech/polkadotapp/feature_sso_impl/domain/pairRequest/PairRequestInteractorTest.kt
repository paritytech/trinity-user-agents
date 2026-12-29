package io.paritytech.polkadotapp.feature_sso_impl.domain.pairRequest

import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_chain_resources_api.domain.slotAllocator.NoFreeStmtStoreSlotsException
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementSlotsForCollection
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlot
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotAllocator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlots
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.mockito.Mockito
import uniffi.truapi.PairHostException
import uniffi.truapi.PairHostOutcome
import uniffi.truapi.PairHostReview
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.PairingProposalMetadata

class PairRequestInteractorTest {
    // Kotlin reflection cannot read the allocator's `allocate`, which takes a context parameter, and mockk reflects
    // over the whole interface to stub a function that returns a `Result`.
    private val slotAllocator = Mockito.mock(StatementStoreSlotAllocator::class.java)

    private val review = PairHostReview(
        peer = PairedSsoPeer(ByteArray(32) { 1 }, ByteArray(32) { 2 }),
        metadata = PairingProposalMetadata("Polkadot Desktop", null, null, null, null),
    )

    /** The device limit screen says how many devices the wallet can pair, which the core's failure does not carry. */
    @Test
    fun `a pairing that finds no free slot fails with the number of slots the wallet has`() = runTest {
        val threeSlots = StatementSlotsForCollection(mockk(), List(3) { StatementStoreSlot.Free(it.toUInt()) })
        whenever(slotAllocator.allocationsFor(review.peer.statementAccountId.intoAccountId()))
            .thenReturn(Result.success(StatementStoreSlots(listOf(threeSlots))))

        val failure = pairingThatEndsWith(Result.failure(PairHostException.NoFreeSlot())).exceptionOrNull()

        assertEquals(3, (failure as NoFreeStmtStoreSlotsException).totalSlots)
    }

    @Test
    fun `any other failure is the core's own`() = runTest {
        val unanswered = Result.failure<PairHostOutcome>(PairHostException.Unanswered("the wallet did not answer"))

        assertEquals(unanswered, pairingThatEndsWith(unanswered))
    }

    private suspend fun pairingThatEndsWith(result: Result<PairHostOutcome>): Result<PairHostOutcome> {
        val pairedHosts = pairedHostsThatPair { confirm ->
            confirm(review)
            result
        }

        return with(StalenessReportCollector.NoOp) {
            PairRequestInteractor(pairedHosts, slotAllocator).pair("polkadotapp://pair?handshake=0x01") { true }
        }
    }
}
