package io.paritytech.polkadotapp.common.utils.network

import io.paritytech.polkadotapp.common.utils.RetryDelayStrategy
import io.paritytech.polkadotapp.common.utils.exponentialRetryDelay
import kotlinx.coroutines.delay
import kotlin.time.Duration.Companion.seconds

suspend fun <T> NetworkStateService.retrying(
    isRetryable: (Throwable) -> Boolean,
    attempt: suspend () -> Result<T>,
): Result<T> {
    var failedOnlineAttempts = 0

    while (true) {
        val result = attempt()
        val error = result.exceptionOrNull() ?: return result
        if (!isRetryable(error)) return result

        if (!isNetworkAvailable.value) {
            awaitNetworkAvailable()
            continue
        }

        failedOnlineAttempts++
        if (failedOnlineAttempts >= MAX_ONLINE_ATTEMPT_COUNT) return result

        delay(NETWORK_RETRY_DELAY.delayFor(failedOnlineAttempts))
    }
}

private const val MAX_ONLINE_ATTEMPT_COUNT = 3

private val NETWORK_RETRY_DELAY: RetryDelayStrategy = exponentialRetryDelay(initialDelay = 1.seconds, maxDelay = 30.seconds)
