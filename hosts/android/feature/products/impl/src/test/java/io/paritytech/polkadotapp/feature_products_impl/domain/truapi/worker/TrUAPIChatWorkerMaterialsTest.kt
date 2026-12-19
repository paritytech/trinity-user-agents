package io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker

import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.mockk.verifyOrder
import io.parity.truapi.MaterialsResolution
import io.parity.truapi.TrUAPIHostRuntime
import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.feature_products_api.model.JsWidget
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.FakeChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.renderer.toJsWidget
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.RenderedMessage
import io.paritytech.polkadotapp.test_shared.testDispatchers
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ColumnProps
import uniffi.truapi.MaterialFailure
import uniffi.truapi.MaterialsProps
import uniffi.truapi.NativeSubscription
import uniffi.truapi.NodeMaterials
import uniffi.truapi.ProductId
import uniffi.truapi.RenderContext
import uniffi.truapi.RendererNode
import uniffi.truapi.RendererObserver
import uniffi.truapi.ResolvedMaterials
import uniffi.truapi.TextProps
import uniffi.truapi.WorkerExecution
import uniffi.truapi.WorkerState

// The RFC asks that a product hear its footer materials are unsupported, since the footer draws them plain.
class TrUAPIChatWorkerMaterialsTest {
    private val productId = ProductId.parse("chat.dot").getOrThrow()
    private val roomId = ProductChatIdParameter("room-1")
    private val messageContext = RenderContext.ChatMessage(roomId = roomId.value, messageId = "msg-1", messageType = "custom")
    private val withMaterials = RendererNode.Materials(MaterialsProps(emptyList()), listOf(RendererNode.Spacer(emptyList())))
    private val withoutMaterials = RendererNode.Column(emptyList(), ColumnProps(horizontalAlignment = null, verticalArrangement = null), emptyList())

    private fun resolution() = mockk<MaterialsResolution>(relaxed = true) {
        every { resolved } returns MutableStateFlow(
            ResolvedMaterials(listOf(NodeMaterials.Plain(MaterialFailure.UNSUPPORTED)), noiseSeed = 0u),
        )
    }

    private val runtime = mockk<TrUAPIHostRuntime>(relaxed = true)

    private fun TestScope.executionDrawing(trees: Flow<RendererNode>, vararg resolutions: MaterialsResolution): WorkerExecution {
        val execution = mockk<WorkerExecution>(relaxed = true)
        every { execution.render(any(), any()) } answers {
            val observer = secondArg<RendererObserver>()
            val drawing = backgroundScope.launch {
                trees.collect(observer::onUpdate)
                observer.onComplete()
            }
            mockk<NativeSubscription>(relaxUnitFun = true) { every { cancel() } answers { drawing.cancel() } }
        }
        if (resolutions.isNotEmpty()) {
            every { runtime.resolveWorkerMaterials(execution, any(), any(), any()) } returnsMany resolutions.toList()
        }
        return execution
    }

    private fun TestScope.worker(execution: WorkerExecution) = TrUAPIChatWorker(
        productId = productId,
        runtime = runtime.apply {
            every { workerExecutionState(productId) } returns flowOf(WorkerState.Running(execution))
        },
        claim = mockk(relaxed = true),
        chatMessaging = FakeChatMessaging(),
        scope = CoroutineScope(StandardTestDispatcher(testScheduler)),
        dispatchers = testDispatchers(),
    )

    private fun TrUAPIChatWorker.renderCard() = renderMessage(roomId, "msg-1", "custom", DataByteArray.empty())

    private fun materialsFace(text: String) = RendererNode.Materials(MaterialsProps(emptyList()), listOf(RendererNode.String(text)))

    private fun shown(tree: RendererNode, materials: MaterialsResolution?) = Result.success(RenderedMessage(tree.toJsWidget(), materials))

    @Test
    fun `a new tree opens its materials before the last one closes, and the end of the card closes them`() = runTest {
        val first = resolution()
        val second = resolution()
        val trees = MutableSharedFlow<RendererNode>()
        val execution = executionDrawing(trees, first, second)
        val drawn = mutableListOf<Result<RenderedMessage>>()
        val card = launch { worker(execution).renderCard().toList(drawn) }
        runCurrent()

        trees.emit(materialsFace("1"))
        runCurrent()
        trees.emit(materialsFace("2"))
        runCurrent()
        card.cancel()
        runCurrent()

        assertEquals(listOf(shown(materialsFace("1"), first), shown(materialsFace("2"), second)), drawn)
        verifyOrder {
            runtime.resolveWorkerMaterials(execution, materialsFace("1"), messageContext, false)
            runtime.resolveWorkerMaterials(execution, materialsFace("2"), messageContext, false)
            first.close()
            second.close()
        }
        verify(exactly = 1) { first.close() }
        verify(exactly = 1) { second.close() }
    }

    // The card keeps its layers after the render ends, because a closed resolution still holds what it last settled.
    @Test
    fun `a render that completes leaves its last card with its materials, closed once`() = runTest {
        val resolution = resolution()
        val execution = executionDrawing(flowOf(withMaterials), resolution)

        val drawn = worker(execution).renderCard().toList()

        assertEquals(listOf(shown(withMaterials, resolution)), drawn)
        verify(exactly = 1) { resolution.close() }
    }

    @Test
    fun `a render that completes while its execution runs keeps its materials open until the card goes`() = runTest {
        val resolution = resolution()
        val execution = executionDrawing(flowOf(withMaterials), resolution)
        val worker = worker(execution)
        every { runtime.workerExecutionState(productId) } returns MutableStateFlow(WorkerState.Running(execution))
        val card = launch { worker.renderCard().collect { } }
        runCurrent()

        verify(exactly = 0) { resolution.close() }

        card.cancel()
        runCurrent()
        verify(exactly = 1) { resolution.close() }
    }

    // The card takes only the newest tree, so nobody but the worker can close the materials of one it skipped.
    @Test
    fun `a tree the card skips still closes its materials once`() = runTest {
        val resolutions = List(3) { resolution() }
        val trees = MutableSharedFlow<RendererNode>()
        val execution = executionDrawing(trees, *resolutions.toTypedArray())
        val busy = CompletableDeferred<Unit>()
        val drawn = mutableListOf<MaterialsResolution?>()
        val card = launch {
            worker(execution).renderCard().collect { message ->
                drawn += message.getOrThrow().materials
                busy.await()
            }
        }
        runCurrent()

        listOf("1", "2", "3").forEach { text ->
            trees.emit(materialsFace(text))
            runCurrent()
        }
        busy.complete(Unit)
        runCurrent()
        card.cancel()
        runCurrent()

        assertEquals(listOf(resolutions.first(), resolutions.last()), drawn)
        resolutions.forEach { resolution -> verify(exactly = 1) { resolution.close() } }
    }

    @Test
    fun `a card that goes while its next tree resolves closes the materials of both`() = runTest {
        val first = resolution()
        val second = resolution()
        val trees = MutableSharedFlow<RendererNode>()
        val execution = executionDrawing(trees, first)
        val card = launch { worker(execution).renderCard().collect { } }
        runCurrent()
        trees.emit(materialsFace("1"))
        runCurrent()
        every { runtime.resolveWorkerMaterials(execution, materialsFace("2"), any(), any()) } answers {
            card.cancel()
            second
        }

        trees.emit(materialsFace("2"))
        runCurrent()

        verify(exactly = 1) { first.close() }
        verify(exactly = 1) { second.close() }
    }

    @Test
    fun `a tree without materials resolves none`() = runTest {
        val execution = executionDrawing(flowOf(withoutMaterials))

        worker(execution).renderCard().toList()

        verify(exactly = 0) { runtime.resolveWorkerMaterials(execution, any(), any(), any()) }
    }

    @Test
    fun `a tree whose materials fail to resolve is still drawn, without materials`() = runTest {
        val execution = executionDrawing(flowOf(withMaterials))
        every { runtime.resolveWorkerMaterials(execution, any(), any(), any()) } throws IllegalStateException()

        val drawn = worker(execution).renderCard().toList()

        assertEquals(listOf(shown(withMaterials, materials = null)), drawn)
    }

    @Test
    fun `a materials node under a text still resolves the tree`() = runTest {
        val tree = RendererNode.Text(emptyList(), TextProps(style = null, color = null), listOf(withMaterials))
        val execution = executionDrawing(flowOf(tree), resolution())

        worker(execution).renderCard().toList()

        verify(exactly = 1) { runtime.resolveWorkerMaterials(execution, tree, messageContext, false) }
    }

    @Test
    fun `a tree that drops its materials closes them while the card stays open`() = runTest {
        val resolution = resolution()
        val trees = MutableSharedFlow<RendererNode>()
        val drawn = mutableListOf<Result<RenderedMessage>>()
        val card = launch { worker(executionDrawing(trees, resolution)).renderCard().toList(drawn) }
        runCurrent()

        trees.emit(withMaterials)
        runCurrent()
        trees.emit(withoutMaterials)
        runCurrent()

        assertEquals(listOf(shown(withMaterials, resolution), shown(withoutMaterials, materials = null)), drawn)
        verify(exactly = 1) { resolution.close() }
        card.cancel()
    }

    @Test
    fun `a footer card with a materials node is reported unsupported once and drawn unchanged`() = runTest {
        val resolution = resolution()
        val execution = executionDrawing(flowOf(withMaterials), resolution)
        val footerContext = RenderContext.ChatRoomFooter(roomId = roomId.value, messageType = "register")

        val drawn = worker(execution).renderRoomFooter(roomId, "register", DataByteArray.empty()).toList()
        advanceUntilIdle()

        assertEquals(listOf(Result.success(JsWidget.Materials(0, listOf(JsWidget.Spacer())))), drawn)
        verifyOrder {
            runtime.resolveWorkerMaterials(execution, withMaterials, footerContext, false)
            resolution.close()
        }
        verify(exactly = 1) { runtime.resolveWorkerMaterials(execution, any(), any(), any()) }
    }
}
