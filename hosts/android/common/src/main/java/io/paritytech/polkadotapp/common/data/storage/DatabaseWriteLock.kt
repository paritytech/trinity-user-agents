package io.paritytech.polkadotapp.common.data.storage

import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Instant

interface DatabaseWriteLock {
    suspend fun <T> withWriteLock(block: suspend () -> T): T
}

suspend fun DatabaseWriteLock.lastMillisecondWithAllWritesCommitted(now: () -> Instant): Instant {
    return withWriteLock { now() } - 1.milliseconds
}
