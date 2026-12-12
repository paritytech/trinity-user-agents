package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.parity.truapi.StackHostBridge
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_products_impl.presentation.stackNotice.StackNotices
import timber.log.Timber
import uniffi.truapi.StackRefreshOutcome
import uniffi.truapi.StackStatus
import javax.inject.Inject

/** Writes each status of the stack the core runs to the app's log, and passes it to the stack banner. */
class AppStackHostBridge @Inject constructor(private val notices: StackNotices) : StackHostBridge {
    override fun stackChanged(status: StackStatus) {
        val lastRefresh = when (val outcome = status.lastRefresh) {
            null -> "none yet"
            StackRefreshOutcome.Current -> "current"
            else -> outcome.toString()
        }
        // Untagged, so the line stays on the device: a failed fetch names what the device could not reach.
        Timber.i(
            "truapi: stack generation %s: stale %b, expired %b, restart required %b, last refresh %s, mismatches %s",
            status.generation,
            status.stale,
            status.expired,
            status.restartRequired,
            lastRefresh,
            status.mismatches,
        )
        runCatching { notices.update(status) }.logFailure("truapi: the stack banner could not take the stack's status")
    }
}
