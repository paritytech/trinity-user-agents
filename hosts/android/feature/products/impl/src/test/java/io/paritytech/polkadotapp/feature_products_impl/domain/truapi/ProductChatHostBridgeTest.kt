package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.parity.truapi.HOST_DEFAULT_CHAT_ROOM_CONFIG
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomStatus
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomIconChange
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatPreviewReactionModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomActivityModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomBadgeModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomConfigModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomPreviewModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.UnknownChatRoomException
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_api.model.RoomParticipation
import io.paritytech.polkadotapp.feature_products_api.model.toChatExtensionId
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.FakeChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductBotMessage
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductRoomFooter
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomRequest
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomResult
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.message.ProductsMessageContent
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatIcon
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatRoom
import io.paritytech.polkadotapp.feature_products_impl.domain.jsEngine.HostCallException
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.ChatCustomBody
import uniffi.truapi.ChatCustomMessage
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatMessageOrigin
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatMessageContent
import uniffi.truapi.ChatPreviewMessage
import uniffi.truapi.ChatPreviewReaction
import uniffi.truapi.ChatReaction
import uniffi.truapi.ChatIconChange
import uniffi.truapi.ChatRoomActivity
import uniffi.truapi.ChatRoomBadge
import uniffi.truapi.ChatRoomChangeOutcome
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ChatRoomMetadata
import uniffi.truapi.ChatRoomParticipation
import uniffi.truapi.ChatRoomPreview
import uniffi.truapi.ChatRoomRegistrationStatus
import uniffi.truapi.ChatRoomState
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

    @Test
    fun `a room without declarations answers the host default config`() = runTest {
        val messaging = mockk<ProductChatMessaging>()
        every { messaging.subscribeChatRooms() } returns flowOf(listOf(ProductChatRoom(ROOM, RoomParticipation.ROOM_HOST)))
        coEvery { messaging.roomDeclarations(ProductChatIdParameter(ROOM)) } returns Result.success(null)

        assertEquals(
            ChatRoomState.Hosted(HOST_DEFAULT_CHAT_ROOM_CONFIG),
            ProductChatHostBridge(productId, messaging).room(ROOM),
        )
    }

    @Test
    fun `a declared config is answered as declared`() = runTest {
        val messaging = mockk<ProductChatMessaging>()
        val declared = ChatRoomConfigModel.HOST_DEFAULT.copy(reactionDetails = true)
        every { messaging.subscribeChatRooms() } returns flowOf(listOf(ProductChatRoom(ROOM, RoomParticipation.ROOM_HOST)))
        coEvery { messaging.roomDeclarations(ProductChatIdParameter(ROOM)) } returns
            Result.success(ChatRoomDeclarations.EMPTY.copy(config = declared))

        assertEquals(
            ChatRoomState.Hosted(HOST_DEFAULT_CHAT_ROOM_CONFIG.copy(reactionDetails = true)),
            ProductChatHostBridge(productId, messaging).room(ROOM),
        )
    }

    // The core refuses a change to a room that the product reaches as a bot with NotRoomHost. A bot room has no
    // configuration, so the bridge answers Bot without reading one.
    @Test
    fun `a bot room answers Bot`() = runTest {
        val messaging = mockk<ProductChatMessaging>()
        every { messaging.subscribeChatRooms() } returns flowOf(listOf(ProductChatRoom(ROOM, RoomParticipation.BOT)))

        assertEquals(ChatRoomState.Bot, ProductChatHostBridge(productId, messaging).room(ROOM))
        coVerify(exactly = 0) { messaging.roomDeclarations(any()) }
    }

    // The core reads Unknown as a room that the product never created. A room that is not listed, or that is gone by
    // the time its declarations are read, must answer Unknown and not a host failure.
    @Test
    fun `a room that does not exist answers Unknown`() = runTest {
        val messaging = mockk<ProductChatMessaging>()
        every { messaging.subscribeChatRooms() } returns flowOf(listOf(ProductChatRoom("gone", RoomParticipation.ROOM_HOST)))
        coEvery { messaging.roomDeclarations(ProductChatIdParameter("gone")) } returns Result.failure(UnknownChatRoomException())
        val bridge = ProductChatHostBridge(productId, messaging)

        assertEquals(ChatRoomState.Unknown, bridge.room(ROOM))
        assertEquals(ChatRoomState.Unknown, bridge.room("gone"))
    }

    @Test
    fun `each declaration reaches the chat binding as a model`() = runTest {
        val messaging = mockk<ProductChatMessaging>()
        val room = ProductChatIdParameter(ROOM)
        coEvery { messaging.createRoom(any()) } returns Result.success(CreateProductRoomResult(CreateRoomStatus.New))
        coEvery { messaging.setRoomConfig(any(), any()) } returns Result.success(Unit)
        coEvery { messaging.setRoomMetadata(any(), any(), any(), any()) } returns Result.success(Unit)
        coEvery { messaging.setRoomPreview(any(), any()) } returns Result.success(Unit)
        coEvery { messaging.deleteRoom(any()) } returns Result.success(Unit)
        val bridge = ProductChatHostBridge(productId, messaging)

        // The configuration arrives with the room, in one call.
        bridge.createRoom(ROOM, "Lobby", null, HOST_DEFAULT_CHAT_ROOM_CONFIG.copy(reactionDetails = true))
        val described = bridge.setRoomMetadata(ROOM, ChatRoomMetadata("Lobby", "Play here", icon = ChatIconChange.Keep, placeholder = null))
        val previewed = bridge.setRoomPreview(
            ROOM,
            ChatRoomPreview(
                5uL,
                ChatRoomBadge.UnreadCount(2u),
                null,
                ChatPreviewReaction("👍", byUser = false, message = null, removed = true),
                3u,
                pinned = false,
                activity = null,
            ),
        )
        val deleted = bridge.deleteRoom(ROOM)

        // This host serves these requests, so the product must not receive Unsupported for them.
        assertEquals(ChatRoomChangeOutcome.APPLIED, described)
        assertEquals(ChatRoomChangeOutcome.APPLIED, previewed)
        assertEquals(ChatRoomChangeOutcome.APPLIED, deleted)

        coVerify { messaging.setRoomConfig(room, ChatRoomConfigModel.HOST_DEFAULT.copy(reactionDetails = true)) }
        coVerify { messaging.setRoomMetadata(room, "Lobby", null, ChatRoomMetadataModel("Play here", placeholder = null)) }
        coVerify {
            messaging.setRoomPreview(
                room,
                ChatRoomPreviewModel(
                    5,
                    ChatRoomBadgeModel.Count(2),
                    null,
                    ChatPreviewReactionModel("👍", byUser = false, message = null, removed = true),
                    3,
                    pinned = false,
                    activity = null,
                ),
            )
        }
        coVerify { messaging.deleteRoom(room) }
    }

    // Only the product pins a room and gives its activity, so the host keeps each value as the product gives it.
    @Test
    fun `the pinning, the image badge, the activity and the empty-room text reach the chat binding`() = runTest {
        val messaging = mockk<ProductChatMessaging>()
        val room = ProductChatIdParameter(ROOM)
        coEvery { messaging.setRoomMetadata(any(), any(), any(), any()) } returns Result.success(Unit)
        coEvery { messaging.setRoomPreview(any(), any()) } returns Result.success(Unit)
        val bridge = ProductChatHostBridge(productId, messaging)

        bridge.setRoomMetadata(ROOM, ChatRoomMetadata("Lobby", null, icon = ChatIconChange.Keep, placeholder = "No games yet"))
        bridge.setRoomPreview(
            ROOM,
            ChatRoomPreview(null, ChatRoomBadge.Image(ImageSource.Bulletin(BULLETIN_CID)), null, null, 0u, pinned = true, activity = ChatRoomActivity("Ben is typing", ongoing = true)),
        )

        coVerify { messaging.setRoomMetadata(room, "Lobby", null, ChatRoomMetadataModel(null, placeholder = "No games yet")) }
        coVerify {
            messaging.setRoomPreview(
                room,
                ChatRoomPreviewModel(
                    null,
                    ChatRoomBadgeModel.Image(BULLETIN_CID),
                    null,
                    null,
                    0,
                    pinned = true,
                    activity = ChatRoomActivityModel("Ben is typing", ongoing = true),
                ),
            )
        }
    }

    // The room keeps a new icon in the form of the icon of createRoom.
    @Test
    fun `a metadata icon replaces the room icon as its data URL`() = runTest {
        val messaging = mockk<ProductChatMessaging>()
        coEvery { messaging.setRoomMetadata(any(), any(), any(), any()) } returns Result.success(Unit)

        ProductChatHostBridge(productId, messaging)
            .setRoomMetadata(ROOM, ChatRoomMetadata("Lobby", null, icon = ChatIconChange.Set(ImageSource.Inline(PNG_SIGNATURE)), placeholder = null))

        coVerify {
            messaging.setRoomMetadata(
                ProductChatIdParameter(ROOM),
                "Lobby",
                RoomIconChange("data:image/png;base64,iVBORw0KGgo="),
                ChatRoomMetadataModel(null, placeholder = null),
            )
        }
    }

    // This host does not resolve Bulletin or archive images yet, so the room shows its default icon, as a room that
    // createRoom gives such an icon does.
    @Test
    fun `a Bulletin metadata icon leaves the room without a custom icon`() = runTest {
        val messaging = mockk<ProductChatMessaging>()
        coEvery { messaging.setRoomMetadata(any(), any(), any(), any()) } returns Result.success(Unit)

        ProductChatHostBridge(productId, messaging)
            .setRoomMetadata(ROOM, ChatRoomMetadata("Lobby", null, icon = ChatIconChange.Set(ImageSource.Bulletin(BULLETIN_CID)), placeholder = null))

        coVerify { messaging.setRoomMetadata(ProductChatIdParameter(ROOM), "Lobby", RoomIconChange(null), ChatRoomMetadataModel(null, placeholder = null)) }
    }

    // Remove must not reach the binding as "keep the icon".
    @Test
    fun `a removed metadata icon removes the room icon`() = runTest {
        val messaging = mockk<ProductChatMessaging>()
        coEvery { messaging.setRoomMetadata(any(), any(), any(), any()) } returns Result.success(Unit)

        ProductChatHostBridge(productId, messaging).setRoomMetadata(ROOM, ChatRoomMetadata("Lobby", null, icon = ChatIconChange.Remove, placeholder = null))

        coVerify { messaging.setRoomMetadata(ProductChatIdParameter(ROOM), "Lobby", RoomIconChange(null), ChatRoomMetadataModel(null, placeholder = null)) }
    }

    // The chat list draws a custom message with the renderer of the product that sent it, as it draws a posted one.
    @Test
    fun `a custom last message is drawn by the renderer of the product`() = runTest {
        val messaging = mockk<ProductChatMessaging>()
        coEvery { messaging.setRoomPreview(any(), any()) } returns Result.success(Unit)
        val custom = ChatPreviewMessage(
            messageId = "m1",
            origin = ChatMessageOrigin("contact"),
            timestamp = 5uL,
            body = ChatMessageBody.Custom(ChatCustomBody("poll", byteArrayOf(1, 2)), alt = "A poll"),
            status = ChatMessageStatus.DELIVERED,
            replyTo = null,
            editedAt = null,
            request = false,
        )

        ProductChatHostBridge(productId, messaging).setRoomPreview(ROOM, ChatRoomPreview(null, null, custom, null, 0u, pinned = false, activity = null))

        val drawn = ChatMessage.Content.Custom(
            rendererId = productId.toChatExtensionId(),
            content = Result.success(ProductsMessageContent("poll", byteArrayOf(1, 2).toDataByteArray(), "A poll")),
        )
        coVerify { messaging.setRoomPreview(ProductChatIdParameter(ROOM), match { it.lastMessage?.content == drawn }) }
    }

    // The room screen reads the host store only, so a room whose product keeps the messages would show nothing. The
    // host refuses it before it creates the room, so no room is left with a behaviour that the product did not ask for.
    @Test
    fun `a room whose product keeps the messages is refused before it exists`() = runTest {
        val messaging = mockk<ProductChatMessaging>()

        val thrown = runCatching {
            ProductChatHostBridge(productId, messaging)
                .createRoom(ROOM, "Lobby", null, HOST_DEFAULT_CHAT_ROOM_CONFIG.copy(productSource = true))
        }.exceptionOrNull()

        assertTrue(thrown is HostChatCreateRoomException.UnsupportedConfig)
        coVerify(exactly = 0) { messaging.createRoom(any()) }
        coVerify(exactly = 0) { messaging.setRoomConfig(any(), any()) }
    }

    // A room of a product built against the earlier client has the default configuration.
    @Test
    fun `a room created without a configuration keeps the default one`() = runTest {
        val api = FakeChatMessaging(onCreateRoom = { Result.success(CreateProductRoomResult(CreateRoomStatus.New)) })

        bridge(api).createRoom(ROOM, "Jollity", null, HOST_DEFAULT_CHAT_ROOM_CONFIG)

        assertEquals(listOf(ProductChatIdParameter(ROOM) to ChatRoomConfigModel.HOST_DEFAULT), api.configs)
    }

    @Test
    fun `a declaration for an unknown room is rejected`() = runTest {
        val messaging = mockk<ProductChatMessaging>()
        coEvery { messaging.setRoomPreview(any(), any()) } returns Result.failure(UnknownChatRoomException())

        val thrown = runCatching {
            ProductChatHostBridge(productId, messaging).setRoomPreview(ROOM, ChatRoomPreview(null, null, null, null, 0u, pinned = false, activity = null))
        }.exceptionOrNull()

        assertTrue(thrown is HostRejection)
        assertTrue(thrown!!.message!!.contains("no such chat room"))
    }

    private fun bridge(api: FakeChatMessaging) = ProductChatHostBridge(productId, api)

    private fun reaction() = ChatReaction(messageId = "msg-1", emoji = "👍")
}

private fun <T> messagingNotSupported(): Result<T> = Result.failure(
    HostCallException(MESSAGING_NOT_SUPPORTED_CODE, "Product messaging is not supported in this context"),
)
