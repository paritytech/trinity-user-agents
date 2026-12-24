package io.paritytech.polkadotapp.feature_products_impl.domain.bot.message

import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_products_api.model.JsUiEvent
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.RecordingWorker
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ProductId

class ProductsMessageRendererEventTest {
    @Test
    fun `a ui event carries the room and message type the core routes by`() {
        val product = Product(ProductId.parse("dim2.dot").getOrThrow(), "Jollity", icon = null)
        val room = ProductChatIdParameter("jollity")
        val content = ProductsMessageContent("weekly-draw", ByteArray(0).toDataByteArray())
        val worker = RecordingWorker()

        ProductsMessageRenderer(mockk(), product, worker, mockk(), mockk(), mockk())
            .dispatchEvent(room, "m1", content, "press", JsUiEvent.Type.ButtonClick)

        val event = worker.events.single()
        assertEquals(listOf("m1", "weekly-draw", "press", room), listOf(event.messageId, event.messageType, event.actionId, event.roomId))
    }
}
