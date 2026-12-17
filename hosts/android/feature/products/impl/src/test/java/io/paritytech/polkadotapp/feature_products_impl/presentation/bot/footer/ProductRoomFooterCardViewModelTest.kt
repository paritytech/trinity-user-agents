package io.paritytech.polkadotapp.feature_products_impl.presentation.bot.footer

import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import io.paritytech.polkadotapp.feature_products_api.model.JsUiEvent
import io.paritytech.polkadotapp.feature_products_api.model.JsWidget
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductRoomFooter
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductWorker
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import uniffi.truapi.LegacyRoomOwnership
import uniffi.truapi.ProductId

private const val ROOM = "jollity"
private val productId = ProductId.parse("dim2.dot").getOrThrow()

class ProductRoomFooterCardViewModelTest {
    private val testDispatcher = StandardTestDispatcher()
    private var ownership: LegacyRoomOwnership? = LegacyRoomOwnership.IMPORTED
    private val chatStoreAccess = mockk<ProductChatStoreAccess> {
        every { legacyRoomOwnership(any(), any()) } answers { ownership }
    }
    private val register = ProductRoomFooter.Card("register", byteArrayOf(1).toDataByteArray())
    private val confirm = ProductRoomFooter.Card("confirm", byteArrayOf(2).toDataByteArray())

    @Before
    fun setUp() = Dispatchers.setMain(testDispatcher)

    @After
    fun tearDown() = Dispatchers.resetMain()

    /** A card the product failed to draw must say so, or the room shows a blank strip and no input. */
    @Test
    fun `a failed render shows the error`() = runTest(testDispatcher) {
        val failure = IllegalStateException("render failed")
        val worker = mockk<ProductWorker> {
            every { renderRoomFooter(any(), any(), any()) } returns flowOf(Result.failure(failure))
        }
        val viewModel = ProductRoomFooterCardViewModel(productId, ROOM, worker, chatStoreAccess)

        viewModel.show(register)
        advanceUntilIdle()

        assertEquals(LoadingState.Error(failure), viewModel.state.value)
    }

    /** A replaced card must stop drawing, or the old render keeps a stream open on the product. */
    @Test
    fun `a replaced card stops the render of the one before`() = runTest(testDispatcher) {
        val registerRender = MutableSharedFlow<Result<JsWidget>>()
        val worker = mockk<ProductWorker> {
            every { renderRoomFooter(any(), "register", any()) } returns registerRender
            every { renderRoomFooter(any(), "confirm", any()) } returns flowOf(Result.success(JsWidget.Spacer()))
        }
        val viewModel = ProductRoomFooterCardViewModel(productId, ROOM, worker, chatStoreAccess)
        viewModel.show(register)
        advanceUntilIdle()

        viewModel.show(confirm)
        advanceUntilIdle()

        assertEquals(listOf(0, LoadingState.Loaded(JsWidget.Spacer())), listOf(registerRender.subscriptionCount.value, viewModel.state.value))
    }

    /** An archived room still draws the docked card, but its buttons and input dispatch nothing. */
    @Test
    fun `a blocked room renders its card without dispatching events`() = runTest(testDispatcher) {
        val worker = mockk<ProductWorker>(relaxed = true) {
            every { renderRoomFooter(any(), any(), any()) } returns flowOf(Result.success(JsWidget.Spacer()))
        }
        ownership = LegacyRoomOwnership.BLOCKED
        val viewModel = ProductRoomFooterCardViewModel(productId, ROOM, worker, chatStoreAccess)

        viewModel.show(register)
        advanceUntilIdle()
        viewModel.handleUiEvent("join", JsUiEvent.Type.ButtonClick)

        assertEquals(LoadingState.Loaded(JsWidget.Spacer()), viewModel.state.value)
        verify(exactly = 0) { worker.dispatchRoomFooterEvent(any(), any(), any(), any()) }
    }

    @Test
    fun `a stale handler stops dispatching once the room becomes pending`() = runTest(testDispatcher) {
        val worker = mockk<ProductWorker>(relaxed = true) {
            every { renderRoomFooter(any(), any(), any()) } returns flowOf(Result.success(JsWidget.Spacer()))
        }
        val viewModel = ProductRoomFooterCardViewModel(productId, ROOM, worker, chatStoreAccess)
        viewModel.show(register)
        advanceUntilIdle()
        val staleHandler: (String, JsUiEvent.Type) -> Unit = viewModel::handleUiEvent

        staleHandler("join", JsUiEvent.Type.ButtonClick)
        ownership = LegacyRoomOwnership.PENDING
        staleHandler("join", JsUiEvent.Type.ButtonClick)

        verify(exactly = 1) { worker.dispatchRoomFooterEvent(any(), any(), "join", JsUiEvent.Type.ButtonClick) }
    }

    /** The screen shows the same card again on every return to the chat, and that must not draw it again. */
    @Test
    fun `showing the same card again keeps its render`() = runTest(testDispatcher) {
        val worker = mockk<ProductWorker>(relaxed = true) {
            every { renderRoomFooter(any(), any(), any()) } returns flowOf(Result.success(JsWidget.Spacer()))
        }
        val viewModel = ProductRoomFooterCardViewModel(productId, ROOM, worker, chatStoreAccess)

        viewModel.show(register)
        viewModel.show(ProductRoomFooter.Card("register", byteArrayOf(1).toDataByteArray()))
        advanceUntilIdle()
        viewModel.handleUiEvent("join", JsUiEvent.Type.ButtonClick)

        verify(exactly = 1) { worker.renderRoomFooter(ProductChatIdParameter(ROOM), "register", any()) }
        verify { worker.dispatchRoomFooterEvent(ProductChatIdParameter(ROOM), "register", "join", JsUiEvent.Type.ButtonClick) }
    }
}
