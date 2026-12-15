package io.paritytech.polkadotapp.feature_chats_impl.data.declarations

import io.novasama.substrate_sdk_android.extensions.fromHex
import io.novasama.substrate_sdk_android.extensions.toHexString
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.database.model.ChatRoomDeclarationsLocal
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import io.paritytech.polkadotapp.feature_chats_impl.domain.roomPolicy.configBytes
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.truapi.ChatRoomBadge
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomPreview
import uniffi.truapi.decodeChatRoomConfig
import uniffi.truapi.decodeChatRoomPreview
import uniffi.truapi.encodeChatRoomPreview

/**
 * The bytes in `chat_room_declarations` (ROOM-BYTES-001) are the bytes that the core's chat room rules make, on every
 * host. The vectors below are the ones the core pins in `host_logic/chat_rooms/tests.rs`, so a change to the stored
 * format fails here and in the core.
 */
class ChatRoomDeclarationsScaleConformanceTest {
    @Test
    fun `the core reads and makes the pinned bytes`() {
        assertEquals(ChatRoomConfig(productSource = true, reactionDetails = false), decodeChatRoomConfig(CONFIG.fromHex()))
        assertEquals(PINNED_PREVIEW_VALUE, decodeChatRoomPreview(PINNED_PREVIEW.fromHex()))
        assertEquals(PINNED_PREVIEW, encodeChatRoomPreview(PINNED_PREVIEW_VALUE).toHexString())
    }

    // The test fixtures write configurations by hand, so they must be the bytes the core reads.
    @Test
    fun `the config bytes of the test fixtures are the ones the core reads`() {
        val configs = listOf(false, true).flatMap { source -> listOf(false, true).map { ChatRoomConfig(source, it) } }

        assertEquals(configs, configs.map { decodeChatRoomConfig(configBytes(it)) })
    }

    @Test
    fun `a stored row reads back as its bytes`() {
        val row = row(config = CONFIG.fromHex(), preview = PINNED_PREVIEW.fromHex())

        val declarations = row.toDomain()

        assertEquals(
            ChatRoomDeclarations(
                storedConfig = row.config!!.toDataByteArray(),
                configGeneration = 4,
                metadata = ChatRoomMetadataModel("About", placeholder = "Nothing here yet"),
                storedPreview = row.preview!!.toDataByteArray(),
            ),
            declarations,
        )
        assertEquals(ChatRoomConfig(productSource = true, reactionDetails = false), declarations.config)
    }

    // Bytes the core did not make, such as a truncated row or a preview without its version byte, read as "not
    // declared": the room keeps the host defaults until the product declares again.
    @Test
    fun `a part that does not decode reads as not declared`() {
        val declarations = row(config = byteArrayOf(9), preview = PINNED_PREVIEW.fromHex().copyOfRange(1, 24)).toDomain()

        assertNull(declarations.config)
        assertNull(decodeChatRoomPreview(declarations.storedPreview!!.value))
    }

    private fun row(config: ByteArray? = null, preview: ByteArray?) = ChatRoomDeclarationsLocal(
        chatId = byteArrayOf(1),
        config = config,
        configGeneration = 4,
        description = "About",
        placeholder = "Nothing here yet",
        preview = preview,
    )

    private companion object {
        const val CONFIG = "0100"

        // A pinned preview with a timestamp, a count badge of 3 and 2 unseen reactions.
        const val PINNED_PREVIEW = "03010068e5cf8b0100000100030000000000020000000100"
        val PINNED_PREVIEW_VALUE = ChatRoomPreview(
            timestamp = 1_700_000_000_000uL,
            badge = ChatRoomBadge.UnreadCount(3u),
            lastMessage = null,
            lastReaction = null,
            unseenReactions = 2u,
            pinned = true,
            activity = null,
        )
    }
}
