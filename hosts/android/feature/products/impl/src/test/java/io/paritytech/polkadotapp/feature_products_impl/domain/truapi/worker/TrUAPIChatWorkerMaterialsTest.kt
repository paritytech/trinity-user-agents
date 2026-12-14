package io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker

import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.mockk.verifyOrder
import io.parity.truapi.MaterialsResolution
import io.parity.truapi.TrUAPIHostRuntime
import uniffi.truapi.WorkerExecution
import uniffi.truapi.WorkerState
import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.feature_products_api.model.JsWidget
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.FakeChatMessaging
import io.paritytech.polkadotapp.test_shared.testDispatchers
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.MaterialFailure
import uniffi.truapi.MaterialsProps
import uniffi.truapi.NodeMaterials
import uniffi.truapi.ProductId
import uniffi.truapi.RenderContext
import uniffi.truapi.RendererObserver
import uniffi.truapi.RendererNode
import uniffi.truapi.ResolvedMaterials

// Chat draws Materials nodes plain, and the RFC asks that the product hear they are unsupported:
// the core reports a chat body's nodes when a resolution of it first answers.
@OptIn(ExperimentalCoroutinesApi::class)
class TrUAPIChatWorkerMaterialsTest {
    private val productId = ProductId.parse("chat.dot").getOrThrow()
    private val roomId = ProductChatIdParameter("room-1")
    private val messageContext = RenderContext.ChatMessage(roomId = roomId.value, messageId = "msg-1", messageType = "custom")
    private val withMaterials = RendererNode.Materials(MaterialsProps(emptyList()), listOf(RendererNode.Spacer(emptyList())))

    private val resolution = mockk<MaterialsResolution>(relaxed = true) {
        every { resolved } returns MutableStateFlow(
            ResolvedMaterials(listOf(NodeMaterials.Plain(MaterialFailure.UNSUPPORTED)), noiseSeed = 0u),
        )
    }

    private val runtime = mockk<TrUAPIHostRuntime>(relaxed = true)

    private fun executionDrawing(tree: RendererNode) = mockk<WorkerExecution>(relaxed = true) {
        every { render(any(), any()) } answers {
            secondArg<RendererObserver>().apply { onUpdate(tree); onComplete() }
            mockk(relaxUnitFun = true)
        }
    }

    private fun TestScope.worker(execution: WorkerExecution) = TrUAPIChatWorker(
        productId = productId,
        runtime = runtime.apply {
            every { resolveWorkerMaterials(execution, any(), any(), any()) } returns resolution
            every { claimWorker(productId) } returns mockk(relaxed = true)
            every { workerExecutionState(productId) } returns flowOf(WorkerState.Running(execution))
        },
        chatMessaging = FakeChatMessaging(),
        scope = CoroutineScope(StandardTestDispatcher(testScheduler)),
        dispatchers = testDispatchers(),
    )

    @Test
    fun `a message with a materials node is reported unsupported once and drawn unchanged`() = runTest {
        val execution = executionDrawing(withMaterials)

        val drawn = worker(execution).renderMessage(roomId, "msg-1", "custom", DataByteArray.empty()).toList()
        advanceUntilIdle()

        assertEquals(listOf(Result.success(JsWidget.Materials(0, listOf(JsWidget.Spacer())))), drawn)
        verifyOrder {
            runtime.resolveWorkerMaterials(execution, withMaterials, messageContext, false)
            resolution.close()
        }
        verify(exactly = 1) { runtime.resolveWorkerMaterials(execution, any(), any(), any()) }
    }
}
