package io.parity.truapi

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
class WorkerClaim internal constructor(private val native: WorkerHold) : AutoCloseable {
    /** Wait for a ready execution, or return null if this claim is released or the session ends. */
    suspend fun waitForExecution(): WorkerExecution? =
        workerStates(native::waitForExecution).filterIsInstance<WorkerState.Running>().firstOrNull()?.execution

    fun release() = native.release()

    override fun close() = release()
}
