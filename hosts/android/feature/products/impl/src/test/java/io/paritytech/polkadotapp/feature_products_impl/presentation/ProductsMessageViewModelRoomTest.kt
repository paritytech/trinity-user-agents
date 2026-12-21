package io.paritytech.polkadotapp.feature_products_impl.presentation

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductsMessageContent
import io.paritytech.polkadotapp.feature_products_api.model.JsUiEvent
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductWorker
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.RecordingWorker
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.StandardTestDispatcher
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
private const val MESSAGE_TYPE = "weekly-draw"

class ProductsMessageViewModelRoomTest {
    private val testDispatcher = StandardTestDispatcher()
    private val product = Product(ProductId.parse("dim2.dot").getOrThrow(), "Jollity", icon = null)
    private var ownership: LegacyRoomOwnership? = null
    private val chatStoreAccess = mockk<ProductChatStoreAccess> {
        every { legacyRoomOwnership(any(), any()) } answers { ownership }
    }

    @Before
    fun setUp() = Dispatchers.setMain(testDispatcher)

    @After
    fun tearDown() = Dispatchers.resetMain()

    @Test
    fun `renders against the message's own room, not one derived from the product`() = runTest(testDispatcher) {
        val worker = RecordingWorker()

        viewModelFor(worker, MESSAGE_TYPE)

        assertEquals(listOf(ProductChatIdParameter(ROOM)), worker.renderedRooms)
    }

    @Test
    fun `a replacement with the same id reopens rendering once and updates the action type`() = runTest(testDispatcher) {
        val worker = RecordingWorker()
        val model = viewModelFor(worker, "first")
        val replacement = ProductsMessageContent("second", byteArrayOf(1).toDataByteArray())
        model.updateContent(replacement)
        model.updateContent(replacement)
        model.updateContent(replacement.copy(data = byteArrayOf(2).toDataByteArray()))
        model.handleUiEvent("press", JsUiEvent.Type.ButtonClick)
        assertEquals(3, worker.renderedRooms.size)
        assertEquals("second", worker.events.single().messageType)
    }

    @Test
    fun `a ui event carries the message type the core routes by`() = runTest(testDispatcher) {
        val worker = RecordingWorker()

        viewModelFor(worker, MESSAGE_TYPE).handleUiEvent("press", JsUiEvent.Type.ButtonClick)

        assertEquals(MESSAGE_TYPE, worker.events.single().messageType)
    }

    @Test
    fun `a blocked room keeps rendering its card but does not dispatch events`() = runTest(testDispatcher) {
        val worker = RecordingWorker()
        ownership = LegacyRoomOwnership.BLOCKED

        val model = viewModelFor(worker, MESSAGE_TYPE)
        model.handleUiEvent("press", JsUiEvent.Type.ButtonClick)

        assertEquals(listOf(ProductChatIdParameter(ROOM)), worker.renderedRooms)
        assertEquals(emptyList<JsUiEvent>(), worker.events)
    }

    @Test
    fun `a pending room does not dispatch events from a stale callback after it becomes read-only`() = runTest(testDispatcher) {
        val worker = RecordingWorker()
        ownership = LegacyRoomOwnership.IMPORTED
        val model = viewModelFor(worker, MESSAGE_TYPE)
        val staleHandler: (String, JsUiEvent.Type) -> Unit = model::handleUiEvent

        staleHandler("press", JsUiEvent.Type.ButtonClick)
        ownership = LegacyRoomOwnership.PENDING
        staleHandler("press", JsUiEvent.Type.ButtonClick)

        assertEquals(1, worker.events.size)
    }

    @Test
    fun `a roomless bot keeps dispatching its events`() = runTest(testDispatcher) {
        val worker = RecordingWorker()
        ownership = LegacyRoomOwnership.BLOCKED

        viewModelFor(worker, MESSAGE_TYPE, roomId = null).handleUiEvent("press", JsUiEvent.Type.ButtonClick)

        assertEquals(1, worker.events.size)
        assertEquals(null, worker.events.single().roomId)
    }

    private fun viewModelFor(worker: ProductWorker, messageType: String, roomId: String? = ROOM) = ProductsMessageViewModel(
        content = ProductsMessageContent(messageType, ByteArray(0).toDataByteArray()),
        messageId = "m1",
        worker = worker,
        product = product,
        roomId = roomId,
        renderObservers = emptySet(),
        chatStoreAccess = chatStoreAccess,
    )
}
