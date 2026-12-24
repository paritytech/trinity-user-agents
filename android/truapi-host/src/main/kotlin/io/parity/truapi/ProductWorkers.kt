package io.parity.truapi

import java.util.WeakHashMap
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.firstOrNull
import uniffi.truapi.NativeMediaCallbacks
import uniffi.truapi.WorkerAttempt
import uniffi.truapi.WorkerEngine
import uniffi.truapi.WorkerHold
import uniffi.truapi.WorkerExecution
import uniffi.truapi.WorkerLaunch
import uniffi.truapi.WorkerState

private val attemptStorageGroups = WeakHashMap<WorkerAttempt, Any>()

// The core can issue an attempt before the runtime constructor returns. Bind the
// group before handing the attempt to the engine, which may open it asynchronously.
internal fun WorkerEngine.withStorageGroup(storageGroup: Any): WorkerEngine = object : WorkerEngine {
    override fun start(attempt: WorkerAttempt): WorkerLaunch {
        synchronized(attemptStorageGroups) { attemptStorageGroups[attempt] = storageGroup }
        return this@withStorageGroup.start(attempt)
    }
}

/** Open the execution for this WebView startup attempt. */
fun WorkerAttempt.openExecution(
    bridge: HostBridge,
    chat: ChatHostBridge? = null,
    game: GameHostBridge? = null,
    media: NativeMediaCallbacks? = null,
): TrUAPIProductExecution {
    val storageGroup = synchronized(attemptStorageGroups) { attemptStorageGroups.getOrPut(this) { Any() } }
    return openExecutionWithBridges(bridge, productId(), storageGroup, chat, game, media) { callbacks ->
        openExecution(callbacks)
    }
}

/** Keeps a reference to one product's worker until released. */
class WorkerClaim internal constructor(private val native: WorkerHold) : AutoCloseable {
    /** Wait for a ready execution, or return null if this claim is released or the session ends. */
    suspend fun waitForExecution(): WorkerExecution? =
        workerStates(native::waitForExecution).filterIsInstance<WorkerState.Running>().firstOrNull()?.execution

    fun release() = native.release()

    override fun close() = release()
}
