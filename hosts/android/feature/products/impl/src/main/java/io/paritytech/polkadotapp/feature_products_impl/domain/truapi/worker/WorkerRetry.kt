package io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker

import io.parity.truapi.TrUAPIHostRuntime
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.retryWhen
import timber.log.Timber
import uniffi.truapi.ProductId
import uniffi.truapi.WorkerExecution
import uniffi.truapi.WorkerState
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

@OptIn(ExperimentalCoroutinesApi::class)
internal fun <T> TrUAPIHostRuntime.renderFollowingWorker(
    productId: ProductId,
    label: String,
    draw: WorkerExecution.() -> Flow<T>,
): Flow<T> = workerExecutionState(productId).flatMapLatest { state ->
    when (state) {
        WorkerState.Idle, WorkerState.Pending -> emptyFlow()
        is WorkerState.Running -> state.execution.draw().reopenAfterFailure(label)
    }
}

/**
 * A stream that fails is opened again, for as long as it is collected and at most [reopens] times.
 * Ending instead would leave what is on screen static for the worker's whole life: a new render is
 * only opened when a different execution is published, and a stop publishes none. The backoff
 * counts every failure of one collection and does not shrink after a successful draw. Once the
 * reopens are spent the last failure is thrown.
 */
fun <T> Flow<T>.reopenAfterFailure(what: String, reopens: Long = Long.MAX_VALUE): Flow<T> = retryWhen { failure, attempt ->
    val reopening = attempt < reopens
    if (reopening) {
        Timber.w(failure, "%s ended, reopening", what)
        delay(reopenBackoff(attempt))
    }
    reopening
}

/** Doubling from [BACKOFF_BASE] to [MAX_BACKOFF]: a slow surface is picked up at once, a broken one is not asked on a loop. */
fun reopenBackoff(attempt: Long): Duration =
    minOf(BACKOFF_BASE * (1 shl attempt.coerceAtMost(MAX_BACKOFF_SHIFT).toInt()), MAX_BACKOFF)

private val BACKOFF_BASE = 1.seconds
private val MAX_BACKOFF = 30.seconds
private const val MAX_BACKOFF_SHIFT = 5L
