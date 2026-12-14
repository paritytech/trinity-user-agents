package io.parity.truapi

import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.firstOrNull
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
    /** Waits for this product's ready execution, or returns null if the session ends. */
    suspend fun waitForExecution(): WorkerExecution? =
        states.filterIsInstance<WorkerState.Running>().firstOrNull()?.execution

    fun release() = native.release()

    override fun close() = release()
}
