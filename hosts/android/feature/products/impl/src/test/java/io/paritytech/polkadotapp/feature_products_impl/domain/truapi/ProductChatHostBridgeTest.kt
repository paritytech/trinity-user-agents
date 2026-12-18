package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.parity.truapi.HOST_DEFAULT_CHAT_ROOM_CONFIG
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomStatus
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_api.model.RoomParticipation
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.FakeChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductBotMessage
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductRoomFooter
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomRequest
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomResult
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatIcon
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatRoom
import io.paritytech.polkadotapp.feature_products_impl.domain.jsEngine.HostCallException
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.ChatCustomMessage
import uniffi.truapi.ChatMessageContent
import uniffi.truapi.ChatReaction
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ChatRoomParticipation
import uniffi.truapi.ChatRoomRegistrationStatus
import uniffi.truapi.HostChatCreateRoomException
import uniffi.truapi.HostRejection
import uniffi.truapi.ImageSource
import uniffi.truapi.ProductId
import java.util.Base64

private const val MESSAGING_NOT_SUPPORTED_CODE = "messaging_not_supported"
private const val ROOM = "jollity"
private const val INLINE_ICON_MAX_BYTES = 64 * 1024
private const val BULLETIN_CID = "bafkreiexamplecid"
private val PNG_SIGNATURE = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)

class ProductChatHostBridgeTest {
    private val productId = ProductId.parse("dim2.dot").getOrThrow()

    @Test
    fun `a text message is posted to the room the core names`() = runTest {
        val api = FakeChatMessaging(onSendMessage = { _, _ -> Result.success("message-id") })

        bridge(api).postMessage(ROOM, ChatMessageContent.Text("hi"), alt = null)

        assertEquals(listOf(ROOM to "hi"), api.sentText)
    }

    @Test
    fun `a custom message carries the product's alt to the host`() = runTest {
        var sent: ProductBotMessage? = null
        val api = FakeChatMessaging(onSendMessage = { _, message -> sent = message; Result.success("message-id") })

        val content = ChatMessageContent.Custom(ChatCustomMessage(messageType = "weekly-draw", payload = byteArrayOf(1)))
        bridge(api).postMessage(ROOM, content, alt = "Weekly draw")

        assertEquals(ProductBotMessage.Custom("weekly-draw", byteArrayOf(1).toDataByteArray(), alt = "Weekly draw"), sent)
    }

    @Test
    fun `an empty room id is rejected by every room-scoped call`() = runTest {
        val api = FakeChatMessaging(onSendMessage = { _, _ -> Result.success("message-id") })
        val bridge = bridge(api)

        val posted = runCatching { bridge.postMessage("", ChatMessageContent.Text("hi"), alt = null) }.exceptionOrNull()
        val created = runCatching { bridge.createRoom("", "Jollity", null, HOST_DEFAULT_CHAT_ROOM_CONFIG) }.exceptionOrNull()
        val footed = runCatching { bridge.setRoomFooter("", ChatRoomFooter.Empty) }.exceptionOrNull()

        assertTrue(posted is HostRejection)
        assertTrue(posted!!.message!!.contains("a chat message needs a room"))
        assertTrue(created is HostRejection)
        assertTrue(created!!.message!!.contains("a chat room needs an id"))
        assertTrue(footed is HostRejection)
        assertTrue(footed!!.message!!.contains("a chat room needs an id"))
        assertTrue(api.sentText.isEmpty())
        assertTrue(api.footers.isEmpty())
    }

    @Test
    fun `an unsupported content variant is rejected by name`() = runTest {
        val api = FakeChatMessaging()

        val thrown = runCatching {
            bridge(api).postMessage(ROOM, ChatMessageContent.Reaction(reaction()), alt = null)
        }.exceptionOrNull()

        assertTrue(thrown is HostRejection)
        assertTrue(thrown!!.message!!.contains("Reaction"))
        assertTrue(api.sentText.isEmpty())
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

    @Test
    fun `a failing createRoom surfaces as a rejection carrying its reason`() = runTest {
        val api = FakeChatMessaging(onCreateRoom = { messagingNotSupported() })

        val thrown = runCatching { bridge(api).createRoom(ROOM, "Jollity", null, HOST_DEFAULT_CHAT_ROOM_CONFIG) }.exceptionOrNull()

        assertTrue(thrown is HostRejection)
        assertTrue(thrown!!.message!!.contains("Product messaging is not supported"))
        assertFalse(thrown.message!!.contains("may still"))
    }

    // An absent icon must not hide the room's manifest icon.
    @Test
    fun `a room registered without an icon keeps its default icon`() = runTest {
        var registered: CreateProductRoomRequest? = null
        val api = FakeChatMessaging(onCreateRoom = { registered = it; Result.success(CreateProductRoomResult(CreateRoomStatus.New)) })

        bridge(api).createRoom(ROOM, "Jollity", null, HOST_DEFAULT_CHAT_ROOM_CONFIG)

        assertEquals(null, registered?.icon)
    }

    // A first-SDK product's inline icon reaches the room as the `data:` URL the product sent.
    @Test
    fun `a room registers an inline icon as its data URL`() = runTest {
        var registered: CreateProductRoomRequest? = null
        val api = FakeChatMessaging(onCreateRoom = { registered = it; Result.success(CreateProductRoomResult(CreateRoomStatus.New)) })

        bridge(api).createRoom(ROOM, "Jollity", ImageSource.Inline(PNG_SIGNATURE), HOST_DEFAULT_CHAT_ROOM_CONFIG)

        assertEquals("data:image/png;base64,iVBORw0KGgo=", registered?.icon?.value)
    }

    // The core accepts inline bytes up to 64 KiB, whose Base64 text exceeds the 64 KiB text limit of a product's icon
    // string, so the bridge must not screen the core's image again as text.
    @Test
    fun `an inline icon at the core's size limit creates the room`() = runTest {
        var registered: CreateProductRoomRequest? = null
        val api = FakeChatMessaging(onCreateRoom = { registered = it; Result.success(CreateProductRoomResult(CreateRoomStatus.New)) })
        val png = PNG_SIGNATURE + ByteArray(INLINE_ICON_MAX_BYTES - PNG_SIGNATURE.size)
        val dataUrl = "data:image/png;base64," + Base64.getEncoder().encodeToString(png)

        val status = bridge(api).createRoom(ROOM, "Jollity", ImageSource.Inline(png), HOST_DEFAULT_CHAT_ROOM_CONFIG)

        assertTrue("the text screen refuses it", ProductChatIcon.fromString(dataUrl).isFailure)
        assertEquals(ChatRoomRegistrationStatus.NEW, status)
        assertEquals(dataUrl, registered?.icon?.value)
    }

    // This host does not resolve Bulletin or archive images yet, so their room keeps its default icon.
    @Test
    fun `a Bulletin or archive icon creates the room without a custom icon`() = runTest {
        val registered = mutableListOf<CreateProductRoomRequest>()
        val api = FakeChatMessaging(onCreateRoom = { registered += it; Result.success(CreateProductRoomResult(CreateRoomStatus.New)) })
        val bridge = bridge(api)

        bridge.createRoom(ROOM, "Jollity", ImageSource.Bulletin(BULLETIN_CID), HOST_DEFAULT_CHAT_ROOM_CONFIG)
        bridge.createRoom(ROOM, "Jollity", ImageSource.Archive("icons/room.png"), HOST_DEFAULT_CHAT_ROOM_CONFIG)

        assertEquals(listOf(null, null), registered.map { it.icon })
    }

    @Test
    fun `a configuration other than the default is refused before the room is created`() = runTest {
        var registered: CreateProductRoomRequest? = null
        val api = FakeChatMessaging(onCreateRoom = { registered = it; Result.success(CreateProductRoomResult(CreateRoomStatus.New)) })
        val sourced = ChatRoomConfig(productSource = true, reactionDetails = false)

        val thrown = runCatching { bridge(api).createRoom(ROOM, "Jollity", null, sourced) }.exceptionOrNull()

        assertTrue("$thrown", thrown is HostChatCreateRoomException.Unknown)
        assertEquals(null, registered)
    }

    @Test
    fun `createRoom maps New and Exists to the core registration status`() = runTest {
        suspend fun statusFor(status: CreateRoomStatus) = bridge(
            FakeChatMessaging(onCreateRoom = { Result.success(CreateProductRoomResult(status)) }),
        ).createRoom(ROOM, "Jollity", null, HOST_DEFAULT_CHAT_ROOM_CONFIG)

        assertEquals(ChatRoomRegistrationStatus.NEW, statusFor(CreateRoomStatus.New))
        assertEquals(ChatRoomRegistrationStatus.EXISTS, statusFor(CreateRoomStatus.Exists))
    }

    @Test
    fun `setRoomFooter maps the core footer onto the room`() = runTest {
        val api = FakeChatMessaging()
        val bridge = bridge(api)

        bridge.setRoomFooter(ROOM, ChatRoomFooter.Empty)
        bridge.setRoomFooter(ROOM, ChatRoomFooter.TextInput)
        bridge.setRoomFooter(ROOM, ChatRoomFooter.Card(ChatCustomMessage("register", byteArrayOf(1))))

        assertEquals(
            listOf(
                ProductChatIdParameter(ROOM) to ProductRoomFooter.Empty,
                ProductChatIdParameter(ROOM) to ProductRoomFooter.TextInput,
                ProductChatIdParameter(ROOM) to ProductRoomFooter.Card("register", byteArrayOf(1).toDataByteArray()),
            ),
            api.footers,
        )
    }

    private fun bridge(api: FakeChatMessaging) = ProductChatHostBridge(productId, api)

    private fun reaction() = ChatReaction(messageId = "msg-1", emoji = "👍")
}

private fun <T> messagingNotSupported(): Result<T> = Result.failure(
    HostCallException(MESSAGING_NOT_SUPPORTED_CODE, "Product messaging is not supported in this context"),
)
