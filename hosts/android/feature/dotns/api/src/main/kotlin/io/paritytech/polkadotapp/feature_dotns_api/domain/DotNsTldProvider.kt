package io.paritytech.polkadotapp.feature_dotns_api.domain

import kotlinx.coroutines.delay
import kotlin.time.Duration.Companion.seconds

/**
 * The dotNS TLD of the Trinity stack the build bundles. The core refuses any copy of the stack
 * that changes it, so it stays the same for as long as the build is installed, and it is the TLD
 * the core runs. There is none only when the bundled stack could not be opened, a broken build.
 */
interface DotNsTldProvider {
    /**
     * The TLD, or `null` when the bundled stack could not be opened. Callers must treat `null` as
     * "not a dotNS decision", never substitute a guess for it.
     */
    fun currentTldOrNull(): DotNsTld?

    /** The TLD, failing when the bundled stack could not be opened. */
    suspend fun getTld(): Result<DotNsTld>
}

/**
 * Gets the TLD, waiting for as long as there is none. Never fails and never guesses. For
 * key-derivation paths, where a fallback guess would mint key material that belongs to no network.
 */
suspend fun DotNsTldProvider.getTldRetrying(): DotNsTld {
    while (true) {
        getTld().getOrNull()?.let { return it }
        delay(TLD_RETRY_INTERVAL)
    }
}

private val TLD_RETRY_INTERVAL = 3.seconds
