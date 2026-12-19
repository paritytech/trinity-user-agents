package io.paritytech.polkadotapp.feature_products_impl.domain.bot

import io.mockk.mockk
import io.mockk.verifySequence
import io.parity.truapi.TrUAPIProductExecution
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_api.model.RoomParticipation
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatRoom
import io.paritytech.polkadotapp.feature_products_impl.domain.jsEngine.HostCallException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BindableProductsBotApiTest {
    private val chatIdParam = ProductChatIdParameter("room")

    private fun bindable() = BindableProductsBotApi()

    @Test
    fun `a card worker gets Chat only while its current surface is bound, including across a restart`() {
        val api = bindable()
        val first = mockk<TrUAPIProductExecution>(relaxed = true)
        val next = mockk<TrUAPIProductExecution>(relaxed = true)
        val removed = FakeChatMessaging()
        val live = FakeChatMessaging()
        api.attach(first)
        api.bind(removed)
        api.bind(live)
        api.unbind(removed)
        api.attach(next)
        api.unbind(live)
        verifySequence {
            first.setChatEnabled(false)
            first.setChatEnabled(true)
            first.setChatEnabled(true)
            next.setChatEnabled(true)
            next.setChatEnabled(false)
        }
    }

    @Test
    fun `outgoing chat calls fail with messaging-not-supported when unbound`() = runTest {
        val api = bindable()

        val result = api.sendMessage(chatIdParam, ProductBotMessage.Text("hi"))

        assertTrue(result.isFailure)
        assertEquals("messaging_not_supported", (result.exceptionOrNull() as? HostCallException)?.code)
    }

    @Test
    fun `outgoing chat calls route to the bound target`() = runTest {
        val api = bindable()
        api.bind(FakeChatMessaging(onSendMessage = { _, _ -> Result.success("m1") }))

        val result = api.sendMessage(chatIdParam, ProductBotMessage.Text("hi"))

        assertEquals("m1", result.getOrThrow())
    }

    @Test
    fun `unbind restores the messaging-not-supported behaviour`() = runTest {
        val api = bindable()
        val messaging = FakeChatMessaging(onSendMessage = { _, _ -> Result.success("m1") })
        api.bind(messaging)
        api.unbind(messaging)

        assertTrue(api.sendMessage(chatIdParam, ProductBotMessage.Text("hi")).isFailure)
    }

    @Test
    fun `an unbound surface reports no rooms instead of never answering`() = runTest {
        val api = bindable()

        assertEquals(emptyList<ProductChatRoom>(), api.subscribeChatRooms().first())
    }

    @Test
    fun `room subscription follows a binding that arrives after the subscriber`() = runTest {
        val api = bindable()
        val rooms = mutableListOf<List<ProductChatRoom>>()
        val collector = launch { api.subscribeChatRooms().toList(rooms) }
        runCurrent()

        val messaging = FakeChatMessaging(rooms = flowOf(listOf(ProductChatRoom("room-1", RoomParticipation.ROOM_HOST))))
        api.bind(messaging)
        runCurrent()

        assertEquals(listOf(emptyList(), listOf("room-1")), rooms.map { list -> list.map { it.roomId } })
        collector.cancel()
    }

    @Test
    fun `a stale release leaves a newer binding alone`() = runTest {
        val api = bindable()
        val replaced = FakeChatMessaging(rooms = flowOf(listOf(ProductChatRoom("room-1", RoomParticipation.ROOM_HOST))))
        val current = FakeChatMessaging(rooms = flowOf(listOf(ProductChatRoom("room-2", RoomParticipation.ROOM_HOST))))
        api.bind(replaced)
        api.bind(current)

        // The replaced extension disposes after the new one has bound; it must not take it with it.
        api.unbind(replaced)

        assertEquals(listOf(listOf("room-2")), listOf(api.subscribeChatRooms().first().map { it.roomId }))
    }

    @Test
    fun `releasing the binding reports no rooms and ignores the released surface`() = runTest {
        val api = bindable()
        val bound = MutableStateFlow(listOf(ProductChatRoom("room-1", RoomParticipation.ROOM_HOST)))
        val messaging = FakeChatMessaging(rooms = bound)
        api.bind(messaging)
        val rooms = mutableListOf<List<ProductChatRoom>>()
        val collector = launch { api.subscribeChatRooms().toList(rooms) }
        runCurrent()

        api.unbind(messaging)
        runCurrent()
        bound.value = listOf(ProductChatRoom("room-2", RoomParticipation.BOT))
        runCurrent()

        assertEquals(listOf(listOf("room-1"), emptyList()), rooms.map { list -> list.map { it.roomId } })
        assertTrue(collector.isActive)
        collector.cancel()
    }

    @Test
    fun `room subscription switches to a replacement binding`() = runTest {
        val api = bindable()
        val first = FakeChatMessaging(rooms = flowOf(listOf(ProductChatRoom("room-1", RoomParticipation.ROOM_HOST))))
        api.bind(first)
        val rooms = mutableListOf<List<ProductChatRoom>>()
        val collector = launch { api.subscribeChatRooms().toList(rooms) }
        runCurrent()

        val second = FakeChatMessaging(rooms = flowOf(listOf(ProductChatRoom("room-2", RoomParticipation.BOT))))
        api.bind(second)
        runCurrent()

        assertEquals(listOf(listOf("room-1"), listOf("room-2")), rooms.map { list -> list.map { it.roomId } })
        collector.cancel()
    }
}
