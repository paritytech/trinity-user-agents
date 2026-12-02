package io.paritytech.polkadotapp.feature_products_api.domain.sso

import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import javax.inject.Inject
import javax.inject.Singleton

/** A paired host, as a confirmation of one of its requests names it. */
data class PairedHost(val name: String, val iconUrl: String)

/**
 * The paired host whose request the core is answering.
 *
 * No confirmation the core raises names the paired host behind it. Requests are answered one at a time, so the
 * host being answered is the one asking.
 */
@Singleton
class AnsweredPairedHost @Inject constructor() {
    private val oneAtATime = Mutex()

    @Volatile
    var current: PairedHost? = null
        private set

    suspend fun <T> answering(host: PairedHost, answer: suspend () -> T): T = oneAtATime.withLock {
        current = host
        try {
            answer()
        } finally {
            current = null
        }
    }
}
