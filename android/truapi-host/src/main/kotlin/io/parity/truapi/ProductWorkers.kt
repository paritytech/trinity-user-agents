package io.parity.truapi

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.firstOrNull
import kotlinx.coroutines.selects.select
import uniffi.truapi.ChatRoom
import uniffi.truapi.HostChatActionSubscribeItem
import uniffi.truapi.HostRendererActionSubscribeItem
import uniffi.truapi.NativeTrUApiHostRuntime
import uniffi.truapi.WorkerAttempt
import uniffi.truapi.WorkerHold
import uniffi.truapi.NativeWorkerExecution
import uniffi.truapi.NativeWorkerExecutionState
import uniffi.truapi.ProductRendererRenderRequest
import uniffi.truapi.ProductRuntimeException
import uniffi.truapi.RenderContext
import uniffi.truapi.RendererNode

/** Open the execution for this WebView startup attempt. */
fun NativeTrUApiHostRuntime.openWorkerExecution(
    attempt: WorkerAttempt,
    bridge: HostBridge,
    chat: ChatHostBridge? = null,
    game: GameHostBridge? = null,
): TrUAPIProductExecution = openExecutionWithBridges(bridge, chat, game) { callbacks ->
    openWorkerExecution(attempt, callbacks)
}

/** Keeps a reference to one product's worker until released. */
class WorkerClaim internal constructor(
    private val native: WorkerHold,
    private val states: Flow<WorkerExecutionState>,
) : AutoCloseable {
    private val released = CompletableDeferred<Unit>()

    /** Waits for this product's ready execution, or returns null if the claim or session ends. */
    suspend fun waitForExecution(): TrUAPIWorkerExecution? = coroutineScope {
        if (released.isCompleted) return@coroutineScope null
        val ready = async { states.filterIsInstance<WorkerExecutionState.Running>().firstOrNull()?.execution }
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

/** An execution borrowed by Chat or Pocket while the worker is running. */
class TrUAPIWorkerExecution internal constructor(private val inner: NativeWorkerExecution) {
    @Throws(ProductRuntimeException::class)
    fun publishChatAction(action: HostChatActionSubscribeItem) = inner.publishChatAction(action)

    fun notifyChatRoomsChanged(rooms: List<ChatRoom>) = inner.notifyChatRoomsChanged(rooms)

    @Throws(ProductRuntimeException::class)
    fun publishRendererAction(item: HostRendererActionSubscribeItem) = inner.publishRendererAction(item)

    fun render(request: ProductRendererRenderRequest): Flow<RendererNode> =
        renderFlow { observer -> inner.render(request, observer) }

    /** Resolve a body drawn by this worker so its product receives material failures. */
    fun resolveMaterials(tree: RendererNode, context: RenderContext, floatFilterable: Boolean): MaterialsResolution =
        MaterialsResolution { observer -> inner.resolveMaterials(tree, context, floatFilterable, observer) }
}

/** The latest state of one product's worker, including startup retries. */
sealed interface WorkerExecutionState {
    data object Idle : WorkerExecutionState
    data object Pending : WorkerExecutionState
    data class Running(val execution: TrUAPIWorkerExecution) : WorkerExecutionState
}

internal fun NativeWorkerExecutionState.toWorkerExecutionState(): WorkerExecutionState = when (this) {
    NativeWorkerExecutionState.Idle -> WorkerExecutionState.Idle
    NativeWorkerExecutionState.Pending -> WorkerExecutionState.Pending
    is NativeWorkerExecutionState.Running -> WorkerExecutionState.Running(TrUAPIWorkerExecution(execution))
}
