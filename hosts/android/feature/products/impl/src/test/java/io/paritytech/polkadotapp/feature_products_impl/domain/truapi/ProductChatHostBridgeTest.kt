package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.parity.truapi.HOST_DEFAULT_CHAT_ROOM_CONFIG
import io.paritytech.polkadotapp.feature_products_api.model.RoomParticipation
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.FakeChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatRoom
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.ChatCustomMessage
import uniffi.truapi.ChatMessageContent
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ChatRoomParticipation
import uniffi.truapi.HostRejection
import uniffi.truapi.ProductId

private const val ROOM = "jollity"

class ProductChatHostBridgeTest {
    private val productId = ProductId.parse("dim2.dot").getOrThrow()

    @Test
    fun `product room writes are rejected instead of reaching native storage`() = runTest {
        val api = FakeChatMessaging()
        val bridge = bridge(api)

        val posted = runCatching { bridge.postMessage(ROOM, ChatMessageContent.Text("hi"), alt = null) }.exceptionOrNull()
        val custom = runCatching {
            bridge.postMessage(
                ROOM,
                ChatMessageContent.Custom(ChatCustomMessage("weekly-draw", byteArrayOf(1))),
                alt = "Weekly draw",
            )
        }.exceptionOrNull()
        val created = runCatching {
            bridge.createRoom(ROOM, "Jollity", null, HOST_DEFAULT_CHAT_ROOM_CONFIG)
        }.exceptionOrNull()
        val configured = runCatching {
            bridge.createRoom(ROOM, "Jollity", null, ChatRoomConfig(productSource = true, reactionDetails = false))
        }.exceptionOrNull()
        val footed = runCatching { bridge.setRoomFooter(ROOM, ChatRoomFooter.Empty) }.exceptionOrNull()

        listOf(posted, custom, created, configured, footed).forEach { thrown ->
            assertTrue("$thrown", thrown is HostRejection)
            assertTrue(thrown!!.message!!.contains("product room writes go through the chat store"))
        }
        assertTrue(api.sentText.isEmpty())
        assertTrue(api.footers.isEmpty())
    }

    @Test
    fun `registerBot is rejected — this host has no bot registry`() = runTest {
        val thrown = runCatching { bridge(FakeChatMessaging()).registerBot("b", "B", "") }.exceptionOrNull()

        assertTrue(thrown is HostRejection)
        assertTrue(thrown!!.message!!.contains("bot registry"))
    }

    @Test
    fun `an unbound surface lists no rooms`() = runTest {
        assertEquals(emptyList<Any>(), bridge(FakeChatMessaging()).listRooms())
    }

    @Test
    fun `listRooms maps the RoomHost and Bot participation strings to the core enum`() = runTest {
        val rooms = listOf(ProductChatRoom("room-1", RoomParticipation.ROOM_HOST), ProductChatRoom("room-2", RoomParticipation.BOT))

        assertEquals(
            listOf(
                "room-1" to ChatRoomParticipation.ROOM_HOST,
                "room-2" to ChatRoomParticipation.BOT,
            ),
            bridge(FakeChatMessaging(rooms = flowOf(rooms))).listRooms().map { it.roomId to it.participatingAs },
        )
    }

    private fun bridge(api: FakeChatMessaging) = ProductChatHostBridge(productId, api)
}
