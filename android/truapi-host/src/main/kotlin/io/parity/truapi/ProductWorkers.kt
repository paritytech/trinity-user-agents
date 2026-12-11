package io.parity.truapi

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.firstOrNull
import kotlinx.coroutines.selects.select
import uniffi.truapi.WorkerAttempt
import uniffi.truapi.WorkerHold
import uniffi.truapi.WorkerExecution
import uniffi.truapi.WorkerState

/** Open the execution for this WebView startup attempt. */
fun WorkerAttempt.openExecution(
    bridge: HostBridge,
    chat: ChatHostBridge? = null,
    game: GameHostBridge? = null,
): TrUAPIProductExecution = openExecutionWithBridges(bridge, chat, game) { callbacks ->
    openExecution(callbacks)
}

/** Keeps a reference to one product's worker until released. */
class WorkerClaim internal constructor(
    private val native: WorkerHold,
    private val states: Flow<WorkerState>,
) : AutoCloseable {
    private val released = CompletableDeferred<Unit>()

    /** Waits for this product's ready execution, or returns null if the claim or session ends. */
    suspend fun waitForExecution(): WorkerExecution? = coroutineScope {
        if (released.isCompleted) return@coroutineScope null
        val ready = async { states.filterIsInstance<WorkerState.Running>().firstOrNull()?.execution }
        try {
            select {
                released.onAwait { null }
                ready.onAwait { it }
            }
        } finally {
            ready.cancel()
        }
    }

    fun release() {
        if (released.complete(Unit)) native.use { it.release() }
    }

    override fun close() = release()
}
