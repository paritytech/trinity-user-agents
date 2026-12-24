package io.paritytech.polkadotapp.feature_products_impl.domain.bot.message

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.feature_products_api.model.JsWidget
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductWorker
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.RecordingWorker
import io.paritytech.polkadotapp.test_shared.testDispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.ProductId
import kotlin.time.Duration.Companion.milliseconds

private const val ROOM = "jollity"
private const val MESSAGE_TYPE = "weekly-draw"

class ProductMessageRendersTest {
    private val product = Product(ProductId.parse("dim2.dot").getOrThrow(), "Jollity", icon = null)
    private val room = ProductChatIdParameter(ROOM)
    private val content = ProductsMessageContent(MESSAGE_TYPE, ByteArray(0).toDataByteArray())
    private val window = ProductMessageRenders.FIRST_TREE_WINDOW
    private val keepAlive = ProductMessageRenders.STREAM_KEEP_ALIVE

    /** Every render is served from this one stream. */
    private val trees = MutableSharedFlow<Result<JsWidget>>()
    private var opened = 0
    private val streamingWorker: ProductWorker = mockk {
        every { renderMessage(any(), any(), any(), any()) } answers { opened++; trees }
    }

    private fun TestScope.renders(observers: Set<ProductMessageRenderObserver> = emptySet()) =
        ProductMessageRenders(testDispatchers(), observers)

    private fun ProductMessageRenders.render(
        roomId: ProductChatIdParameter,
        messageId: String,
        content: ProductsMessageContent,
        worker: ProductWorker = streamingWorker,
    ) = render(product, worker, roomId, messageId, content)

    /** A cell on screen: observes the state until cancelled. */
    private fun TestScope.shown(state: StateFlow<LoadingState<JsWidget>>): Job = launch { state.collect {} }

    private suspend fun drawTree() {
        trees.emit(Result.success(JsWidget.Spacer()))
    }

    @Test
    fun `renders against the message's own room, not one derived from the product`() = runTest {
        val worker = RecordingWorker()

        val cell = shown(renders().render(room, "m1", content, worker))
        runCurrent()

        assertEquals(listOf(room), worker.renderedRooms)
        cell.cancel()
    }

    @Test
    fun `a message nobody shows opens no stream`() = runTest {
        renders().render(room, "m1", content)
        advanceTimeBy(window + 1.milliseconds)

        assertEquals(0, opened)
    }

    @Test
    fun `a message shown again reads its last tree without a second render`() = runTest {
        val renders = renders()
        val first = renders.render(room, "m1", content)
        val cell = shown(first)
        runCurrent()
        drawTree()
        runCurrent()
        cell.cancel()

        val again = renders.render(room, "m1", content)
        val cellAgain = shown(again)
        runCurrent()

        assertEquals(LoadingState.Loaded(JsWidget.Spacer()), again.value)
        assertSame(first.value, again.value)
        assertEquals(1, opened)
        cellAgain.cancel()
    }

    @Test
    fun `a cell left for longer than the keep-alive closes its stream, and reopens it behind its tree when shown again`() = runTest {
        val state = renders().render(room, "m1", content)
        val cell = shown(state)
        runCurrent()
        drawTree()
        runCurrent()
        cell.cancel()
        advanceTimeBy(keepAlive + 1.milliseconds)

        assertEquals("the stream must not outlive the cell", 0, trees.subscriptionCount.value)
        assertEquals(LoadingState.Loaded(JsWidget.Spacer()), state.value)

        val cellAgain = shown(state)
        runCurrent()
        advanceTimeBy(window + 1.milliseconds)

        assertEquals(2, opened)
        assertEquals("a reopened stream that has drawn nothing yet keeps the tree", LoadingState.Loaded(JsWidget.Spacer()), state.value)
        cellAgain.cancel()
    }

    @Test
    fun `a message with no tree inside the window reads as failed, then draws when its tree arrives`() = runTest {
        val state = renders().render(room, "m1", content)
        val cell = shown(state)
        advanceTimeBy(window - 1.milliseconds)
        assertEquals(LoadingState.Loading, state.value)
        advanceTimeBy(2.milliseconds)
        assertTrue(state.value is LoadingState.Error)

        drawTree()
        runCurrent()

        assertEquals(LoadingState.Loaded(JsWidget.Spacer()), state.value)
        cell.cancel()
    }

    @Test
    fun `a tree drawn inside the window is not replaced when the window passes`() = runTest {
        val state = renders().render(room, "m1", content)
        val cell = shown(state)
        runCurrent()
        drawTree()
        runCurrent()

        advanceTimeBy(window + 1.milliseconds)

        assertEquals(LoadingState.Loaded(JsWidget.Spacer()), state.value)
        cell.cancel()
    }

    @Test
    fun `a failure after a draw keeps the tree`() = runTest {
        val state = renders().render(room, "m1", content)
        val cell = shown(state)
        runCurrent()
        drawTree()
        runCurrent()

        trees.emit(Result.failure(IllegalStateException("boom")))
        runCurrent()

        assertEquals(LoadingState.Loaded(JsWidget.Spacer()), state.value)
        cell.cancel()
    }

    @Test
    fun `a stream that throws after a draw keeps the tree`() = runTest {
        val worker: ProductWorker = mockk {
            every { renderMessage(any(), any(), any(), any()) } returns flow {
                emit(Result.success(JsWidget.Spacer()))
                throw IllegalStateException("boom")
            }
        }

        val state = renders().render(room, "m1", content, worker)
        val cell = shown(state)
        runCurrent()

        assertEquals(LoadingState.Loaded(JsWidget.Spacer()), state.value)
        cell.cancel()
    }

    @Test
    fun `a failed message is rendered again the next time it is shown`() = runTest {
        val renders = renders()
        val cell = shown(renders.render(room, "m1", content))
        advanceTimeBy(window + 1.milliseconds)
        cell.cancel()

        val again = renders.render(room, "m1", content)
        val cellAgain = shown(again)
        runCurrent()

        assertEquals(LoadingState.Loading, again.value)
        assertEquals(2, opened)
        cellAgain.cancel()
    }

    @Test
    fun `a failed message rendered again drops its first stream`() = runTest {
        val renders = renders()
        val cell = shown(renders.render(room, "m1", content))
        advanceTimeBy(window + 1.milliseconds)
        cell.cancel()

        val cellAgain = shown(renders.render(room, "m1", content))
        runCurrent()

        assertEquals(1, trees.subscriptionCount.value)
        cellAgain.cancel()
    }

    @Test
    fun `a worker that throws reads as failed instead of taking the process down`() = runTest {
        val worker: ProductWorker = mockk {
            every { renderMessage(any(), any(), any(), any()) } throws IllegalStateException("no runtime")
        }

        val state = renders().render(room, "m1", content, worker)
        val cell = shown(state)
        runCurrent()

        assertEquals("no runtime", (state.value as LoadingState.Error).exception.message)
        cell.cancel()
    }

    @Test
    fun `a message keeps its tree for the product it belongs to alone`() = runTest {
        val renders = renders()
        val other = Product(ProductId.parse("other.dot").getOrThrow(), "Other", icon = null)
        val cell = shown(renders.render(room, "m1", content))
        runCurrent()
        drawTree()
        runCurrent()

        assertEquals(LoadingState.Loading, renders.render(other, streamingWorker, room, "m1", content).value)
        cell.cancel()
    }

    @Test
    fun `a message is rendered anew on a replacement worker`() = runTest {
        val renders = renders()
        val cell = shown(renders.render(room, "m1", content))
        runCurrent()
        drawTree()
        runCurrent()
        cell.cancel()
        val replacement = RecordingWorker()

        val cellAgain = shown(renders.render(room, "m1", content, replacement))
        runCurrent()

        assertEquals(listOf(room), replacement.renderedRooms)
        assertEquals("the replaced stream is dropped", 0, trees.subscriptionCount.value)
        cellAgain.cancel()
    }

    @Test
    fun `past the cap the message shown longest ago is forgotten`() = runTest {
        val renders = renders()
        val cells = listOf("m1", "m2").map { shown(renders.render(room, it, content)) }
        runCurrent()
        drawTree()
        runCurrent()
        cells.forEach { it.cancel() }
        renders.render(room, "m1", content)

        repeat(ProductMessageRenders.MAX_RENDERS - 1) { renders.render(room, "filler-$it", content) }
        runCurrent()

        assertEquals("the forgotten message's stream is dropped", 1, trees.subscriptionCount.value)
        assertEquals(LoadingState.Loaded(JsWidget.Spacer()), renders.render(room, "m1", content).value)
        assertEquals(LoadingState.Loading, renders.render(room, "m2", content).value)
    }

    @Test
    fun `each tree reaching the screen is reported to the observers`() = runTest {
        val rendered = mutableListOf<ProductId>()
        val observer = object : ProductMessageRenderObserver {
            override fun onMessageRendered(productId: ProductId) {
                rendered += productId
            }
        }

        val cell = shown(renders(setOf(observer)).render(room, "m1", content))
        runCurrent()
        drawTree()
        drawTree()
        runCurrent()

        assertEquals(listOf(product.id, product.id), rendered)
        cell.cancel()
    }
}
