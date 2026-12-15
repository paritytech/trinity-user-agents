package io.paritytech.polkadotapp.feature_chats_impl.data.declarations

import io.novasama.substrate_sdk_android.extensions.fromHex
import io.novasama.substrate_sdk_android.extensions.toHexString
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.database.model.ChatRoomDeclarationsLocal
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatMessageRendererId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomRules
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.AlwaysFailCustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.CustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.scale.toData
import kotlinx.serialization.encodeToByteArray
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.truapi.ChatPreviewReaction
import uniffi.truapi.ChatRoomActivity
import uniffi.truapi.ChatRoomBadge
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomConfigDecision
import uniffi.truapi.ChatRoomPreview
import uniffi.truapi.ImageSource
import uniffi.truapi.chatRoomConfigDecision
import uniffi.truapi.decodeChatRoomConfig
import uniffi.truapi.decodeChatRoomPreview
import uniffi.truapi.encodeChatRoomPreview

/**
 * Backward compatibility of the bytes in `chat_room_declarations` (ROOM-BYTES-001). The core's chat room rules read and
 * write them in the Android layout: the config keeps its first stored layout, and a preview in its first layout still
 * decodes. A preview that an earlier build stored with the message content of the app still shows its messages.
 *
 * DO NOT modify the encoded hex values below: they are the frozen format that must always decode.
 */
class ChatRoomDeclarationsScaleConformanceTest {
    private val noCustomContent = AlwaysFailCustomContentDecoder()
    private val layout = ProductRoomRules.layout

    @Test
    fun `the frozen configs decode and a declared config is stored in the first layout`() {
        assertEquals(ChatRoomConfig(productSource = true, reactionDetails = false), decodeChatRoomConfig(CONFIG.fromHex()))
        assertEquals(DEFAULT_CONFIG, decodeChatRoomConfig(CONFIG_DEFAULT.fromHex()))
        val declared = DEFAULT_CONFIG.copy(reactionDetails = true)
        val decision = chatRoomConfigDecision(null, declared, ProductRoomRules.support, layout) as ChatRoomConfigDecision.Store
        assertEquals(CONFIG_REACTION_DETAILS, decision.config.toHexString())
    }

    // A preview stored before the pinning and the activity keeps its row, unpinned and without an activity.
    @Test
    fun `previews in the first layout decode with each badge`() {
        assertEquals(
            ChatRoomPreview(
                timestamp = 1_700_000_000_000uL,
                badge = ChatRoomBadge.UnreadCount(3u),
                lastMessage = null,
                lastReaction = ChatPreviewReaction(emoji = "👍", byUser = false, message = null, removed = false),
                unseenReactions = 2u,
                pinned = false,
                activity = null,
            ),
            corePreview(PREVIEW),
        )
        assertEquals(ChatRoomBadge.UnreadCount(0u), corePreview(PREVIEW_HIDDEN)?.badge)
    }

    @Test
    fun `a pinned preview with an image badge and an activity encodes to the frozen bytes and decodes back`() {
        val preview = ChatRoomPreview(
            timestamp = null,
            badge = ChatRoomBadge.Image(ImageSource.Bulletin("https://example.invalid/badge.png")),
            lastMessage = null,
            lastReaction = null,
            unseenReactions = 0u,
            pinned = true,
            activity = ChatRoomActivity("Ben is typing", ongoing = true),
        )

        assertEquals(PREVIEW_PINNED, encodeChatRoomPreview(preview, layout).toHexString())
        assertEquals(preview, corePreview(PREVIEW_PINNED))
    }

    @Test
    fun `a stored row reads back as its bytes, with no legacy preview`() {
        val row = row(config = CONFIG.fromHex(), preview = PREVIEW_PINNED.fromHex())

        val declarations = row.toDomain(noCustomContent)

        assertEquals(
            ChatRoomDeclarations(
                storedConfig = row.config!!.toDataByteArray(),
                configGeneration = 4,
                metadata = ChatRoomMetadataModel("About", placeholder = "Nothing here yet"),
                storedPreview = row.preview!!.toDataByteArray(),
                legacyPreview = null,
            ),
            declarations,
        )
        assertEquals(ChatRoomConfig(productSource = true, reactionDetails = false), declarations.config)
    }

    // An earlier build stored the message of a preview with the content of the app. The core cannot read it, so the
    // host reads the messages itself and gives the core the same preview without them.
    @Test
    fun `a legacy preview with a message keeps its message and its row`() {
        val legacy = ChatRoomPreviewLocal(
            timestamp = 9,
            badge = ChatRoomBadgeLocal.UnreadCount(1),
            lastMessage = previewMessage(ChatMessage.Content.Text("hi"), noCustomContent),
            lastReaction = null,
            unseenReactions = 0,
            pinned = true,
            activity = null,
        )

        val declarations = row(preview = BinaryScale.encodeToByteArray(legacy)).toDomain(noCustomContent)

        assertEquals("hi", (declarations.legacyPreview!!.lastMessage!!.content as ChatMessage.Content.Text).text)
        assertEquals(
            ChatRoomPreview(
                timestamp = 9uL,
                badge = ChatRoomBadge.UnreadCount(1u),
                lastMessage = null,
                lastReaction = null,
                unseenReactions = 0u,
                pinned = true,
                activity = null,
            ),
            decodeChatRoomPreview(declarations.storedPreview!!.value, layout),
        )
    }

    // The renderer of the product encodes and decodes a custom message, so the chat list keeps the content that the
    // room screen draws.
    @Test
    fun `a legacy custom preview message keeps the content of its renderer`() {
        val content = ChatMessage.Content.Custom(rendererId = "game.dot", content = Result.success("poll"))
        val legacy = ChatRoomPreviewLocal(
            timestamp = null,
            badge = null,
            lastMessage = previewMessage(content, TextContent),
            lastReaction = null,
            unseenReactions = 0,
            pinned = false,
            activity = null,
        )

        val declarations = row(preview = BinaryScale.encodeToByteArray(legacy)).toDomain(TextContent)

        assertEquals(content, declarations.legacyPreview!!.lastMessage!!.content)
    }

    @Test
    fun `a part that does not decode reads as not declared`() {
        val declarations = row(config = byteArrayOf(9), preview = byteArrayOf(1, 9)).toDomain(noCustomContent)

        assertNull(declarations.config)
        assertNull(declarations.legacyPreview)
        assertNull(decodeChatRoomPreview(declarations.storedPreview!!.value, layout))
    }

    private fun corePreview(hex: String): ChatRoomPreview? {
        val declarations = row(preview = hex.fromHex()).toDomain(noCustomContent)
        assertNull(declarations.legacyPreview)
        return decodeChatRoomPreview(declarations.storedPreview!!.value, layout)
    }

    private fun row(config: ByteArray? = null, preview: ByteArray?) = ChatRoomDeclarationsLocal(
        chatId = byteArrayOf(1),
        config = config,
        configGeneration = 4,
        description = "About",
        placeholder = "Nothing here yet",
        preview = preview,
        features = null,
        contact = null,
    )

    private fun previewMessage(content: ChatMessage.Content, decoder: CustomContentDecoder) = PreviewMessageLocal(
        messageId = "m1",
        participantId = "product",
        timestamp = 5,
        content = content.toData(decoder),
        status = PreviewMessageStatusLocal.SENT,
        replyTo = null,
        editedAt = null,
        request = false,
    )

    private object TextContent : CustomContentDecoder {
        override fun decode(rendererId: CustomChatMessageRendererId, content: ByteArray): Result<Any?> =
            Result.success(content.decodeToString())

        override fun encode(rendererId: CustomChatMessageRendererId, value: Any?): Result<ByteArray> =
            Result.success((value as String).encodeToByteArray())
    }

    private companion object {
        val DEFAULT_CONFIG = ChatRoomConfig(productSource = false, reactionDetails = false)

        const val CONFIG = "01000100010810f09f918d10f09f94a5011841736b206d6501"
        const val CONFIG_DEFAULT = "00000000000000"
        const val CONFIG_REACTION_DETAILS = "00010000000000"
        const val PREVIEW = "010068e5cf8b010000010103000000000110f09f918d00000002000000"
        const val PREVIEW_HIDDEN = "000100000000000000"
        const val PREVIEW_PINNED = "0001028468747470733a2f2f6578616d706c652e696e76616c69642f62616467652e706e6700000000000001013442656e20697320747970696e6701"
    }
}
