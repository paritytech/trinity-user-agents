package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.PairHostReview
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.PairingProposalMetadata

class PendingHostPairingTest {
    private val review = PairHostReview(
        peer = PairedSsoPeer(ByteArray(32) { 1 }, ByteArray(32) { 2 }),
        metadata = PairingProposalMetadata(null, null, null, null, null),
    )
    private val pending = PendingHostPairing()

    /** A question with nobody to show it to must not pair a host behind the user's back. */
    @Test
    fun `a question that no screen waits for is declined`() = runTest {
        pending.during(PendingHostPairing.Pairing({ true }, StalenessReportCollector.NoOp)) { }

        assertEquals(false, pending.confirm(review))
    }
}
