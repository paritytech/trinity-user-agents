package io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker

import io.parity.truapi.MaterialsResolution
import io.parity.truapi.TrUAPIHostRuntime
import io.parity.truapi.WorkerClaim
import io.parity.truapi.render
import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_products_api.model.JsUiEvent
import io.paritytech.polkadotapp.feature_products_api.model.JsWidget
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.renderer.hasMaterials
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.renderer.toJsWidget
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductWorker
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.RenderedMessage
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import timber.log.Timber
import uniffi.truapi.ChatActionPayload
import uniffi.truapi.ChatMessageContent
import uniffi.truapi.HostChatActionSubscribeItem
import uniffi.truapi.HostRendererActionSubscribeItem
import uniffi.truapi.ProductId
import uniffi.truapi.ProductRendererRenderRequest
import uniffi.truapi.RenderContext
import uniffi.truapi.RendererNode
import uniffi.truapi.WorkerExecution
import uniffi.truapi.WorkerState
import kotlin.time.Duration.Companion.seconds

class TrUAPIChatWorker(
    private val productId: ProductId,
    private val runtime: TrUAPIHostRuntime,
    private val claim: WorkerClaim,
    private val chatMessaging: ProductChatMessaging,
    private val scope: CoroutineScope,
    private val dispatchers: CoroutineDispatchers,
) : ProductWorker {
    init {
        scope.launch {
            runtime.workerExecutionState(productId).collectLatest { state ->
                if (state is WorkerState.Running) {
                    TrUAPIChatRoomForwarding(productId, state.execution, chatMessaging).forward()
                }
            }
        }
    }

    override suspend fun onUserMessage(roomId: ProductChatIdParameter?, text: String): Result<Unit> {
        if (roomId == null) return roomlessFailure("message")
        return runCancellableCatching {
            val execution = checkNotNull(claim.waitForExecution()) { "TrUAPI worker for ${productId.value} stopped before it ran" }
            execution.publishChatAction(
                HostChatActionSubscribeItem(
                    roomId = roomId.value,
                    peer = NATIVE_PEER,
                    payload = ChatActionPayload.MessagePosted(ChatMessageContent.Text(text)),
                ),
            )
        }.logFailure("truapi.chat.action for ${productId.value}")
    }

    override fun renderMessage(
        roomId: ProductChatIdParameter?,
        messageId: ChatMessageId,
        messageType: String,
        messageData: DataByteArray,
    ): Flow<Result<RenderedMessage>> {
        if (roomId == null) return flowOf(roomlessFailure("render"))
        return render(
            RenderContext.ChatMessage(roomId = roomId.value, messageId = messageId, messageType = messageType),
            messageData.value,
            "${productId.value}/$messageId",
        )
    }

    /** Draws the card the product docked in the footer of [roomId]. */
    override fun renderRoomFooter(roomId: ProductChatIdParameter, messageType: String, payload: DataByteArray): Flow<Result<JsWidget>> =
        render(
            RenderContext.ChatRoomFooter(roomId = roomId.value, messageType = messageType),
            payload.value,
            "${productId.value} footer of ${roomId.value}",
        ).map { drawn -> drawn.map { it.widget } }

    private fun render(context: RenderContext, payload: ByteArray, label: String): Flow<Result<RenderedMessage>> =
        flow {
            var shown: MaterialsResolution? = null
            try {
                runtime.renderFollowingWorker(productId, "TrUAPI chat render for $label") {
                    chatRender(context, payload, label)
                }.collect { drawn ->
                    val replaced = shown
                    shown = drawn.getOrNull()?.materials
                    try {
                        emit(drawn)
                    } finally {
                        replaced?.close()
                    }
                }
            } finally {
                shown?.close()
            }
        }
            .conflate()
            .flowOn(dispatchers.computation)

    override fun dispatchEvent(event: JsUiEvent) {
        val roomId = event.roomId
        if (roomId == null) {
            Timber.w("TrUAPI chat dispatchEvent for %s/%s dropped: no room id", productId.value, event.messageId)
            return
        }
        val context = RenderContext.ChatMessage(roomId = roomId.value, messageId = event.messageId, messageType = event.messageType)
        publishRendererAction(context, event.actionId, event.eventType)
    }

    /** A press inside the card the product docked in the footer of [roomId]. */
    override fun dispatchRoomFooterEvent(roomId: ProductChatIdParameter, messageType: String, actionId: String, eventType: JsUiEvent.Type) {
        publishRendererAction(RenderContext.ChatRoomFooter(roomId = roomId.value, messageType = messageType), actionId, eventType)
    }

    private fun publishRendererAction(context: RenderContext, actionId: String, eventType: JsUiEvent.Type) {
        runCatching {
            runtime.publishWorkerRendererAction(productId, HostRendererActionSubscribeItem(context, actionId, eventType.toActionPayload()))
        }.logFailure("truapi.renderer.action '$actionId' for ${productId.value}")
    }

    private fun <T> roomlessFailure(what: String): Result<T> {
        val reason = "TrUAPI chat $what for ${productId.value} carries no room id"
        Timber.w(reason)
        return Result.failure(IllegalArgumentException(reason))
    }

    private fun WorkerExecution.chatRender(context: RenderContext, payload: ByteArray, label: String): Flow<Result<RenderedMessage>> =
        flow {
            var drew = false
            render(ProductRendererRenderRequest(context, payload))
                .collect { node ->
                    drew = true
                    val materials = when {
                        !node.hasMaterials() -> null
                        context is RenderContext.ChatMessage -> resolveMessageMaterials(node, context, label)
                        else -> {
                            scope.launch { reportMaterialsUnsupported(node, context, label) }
                            null
                        }
                    }
                    try {
                        emit(Result.success(RenderedMessage(node.toJsWidget(), materials)))
                    } catch (cause: CancellationException) {
                        materials?.close()
                        throw cause
                    }
                }
            // A stream closed before its first tree would otherwise leave the cell loading for the
            // execution's whole life; a card keeps its last face, a cell has none.
            if (!drew) throw StreamDrewNothing()
        }
            // The execution went away, not the render: end quietly and let the replacement draw.
            .catch { cause -> if (cause !is CancellationException) throw cause }

    private fun WorkerExecution.resolveMessageMaterials(
        tree: RendererNode,
        context: RenderContext.ChatMessage,
        label: String,
    ): MaterialsResolution? =
        runCancellableCatching { runtime.resolveWorkerMaterials(this, tree, context, floatFilterable = false) }
            .logFailure("TrUAPI chat materials for $label")
            .getOrNull()

    // A chat-context resolution settles every node `Unsupported` and reports it before its first value.
    private suspend fun WorkerExecution.reportMaterialsUnsupported(tree: RendererNode, context: RenderContext, label: String) {
        runCancellableCatching {
            runtime.resolveWorkerMaterials(this, tree, context, floatFilterable = false).use { resolution ->
                withTimeoutOrNull(MATERIALS_REPORT_TIMEOUT) { resolution.resolved.first { it != null } }
            }
        }.logFailure("TrUAPI chat materials report for $label")
    }

    private class StreamDrewNothing : Exception("the render stream ended without drawing")

    private fun JsUiEvent.Type.toActionPayload(): ByteArray = when (this) {
        JsUiEvent.Type.ButtonClick -> ByteArray(0)
        is JsUiEvent.Type.InputFieldValueChange -> newValue.toByteArray(Charsets.UTF_8)
    }

    private companion object {
        const val NATIVE_PEER = "native"
        val MATERIALS_REPORT_TIMEOUT = 1.seconds
    }
}
