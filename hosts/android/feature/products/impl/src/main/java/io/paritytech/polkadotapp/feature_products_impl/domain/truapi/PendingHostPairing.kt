package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.truapi.PairHostReview
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class PendingHostPairing @Inject constructor() {
    private val oneAtATime = Mutex()

    @Volatile
    private var current: Pairing? = null

    val diagnostics: StalenessReportCollector
        get() = current?.diagnostics ?: StalenessReportCollector.NoOp

    suspend fun <T> during(pairing: Pairing, pair: suspend () -> T): T = oneAtATime.withLock {
        current = pairing
        try {
            pair()
        } finally {
            current = null
        }
    }

    suspend fun confirm(review: PairHostReview): Boolean = current?.confirm?.invoke(review) ?: false

    class Pairing(
        val confirm: suspend (PairHostReview) -> Boolean,
        val diagnostics: StalenessReportCollector,
    )
}
