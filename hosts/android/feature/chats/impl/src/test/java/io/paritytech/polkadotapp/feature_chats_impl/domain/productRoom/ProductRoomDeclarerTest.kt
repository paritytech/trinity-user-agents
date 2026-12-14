package io.paritytech.polkadotapp.feature_chats_impl.domain.productRoom

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.mockk
import io.mockk.slot
import io.paritytech.polkadotapp.feature_chats_api.domain.ChatRoomDeclarationsRepository
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomIconChange
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomRules
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.UnknownChatRoomException
import io.paritytech.polkadotapp.feature_chats_api.domain.usecase.DeleteRoomUseCase
import io.paritytech.polkadotapp.feature_chats_impl.data.declarations.ChatRoomDeclarationsWriter
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRoomRepository
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomConfigDecision
import uniffi.truapi.ChatRoomDeleteDecision
import uniffi.truapi.ChatRoomPreview
import uniffi.truapi.decodeChatRoomPreview
import uniffi.truapi.encodeChatRoomConfig

class ProductRoomDeclarerTest {
    private val extensionId = "ProductBot_game.dot"
    private val room = ChatId.forExtensionRoom(extensionId, "lobby")

    private val chatRoomRepository: ChatRoomRepository = mockk(relaxed = true)
    private val chatMessageRepository: ChatMessageRepository = mockk(relaxed = true)
    private val declarationsRepository: ChatRoomDeclarationsRepository = mockk()
    private val deleteRoomUseCase: DeleteRoomUseCase = mockk(relaxed = true)
    private val writer = FakeDeclarationsWriter()

    private val declarer = ProductRoomDeclarer(
        chatRoomRepository = chatRoomRepository,
        chatMessageRepository = chatMessageRepository,
        declarationsRepository = declarationsRepository,
        declarationsWriter = writer,
        deleteRoomUseCase = deleteRoomUseCase,
    )

    @Test
    fun `a declaration for a room that does not exist fails as an unknown room`() = runBlocking<Unit> {
        withRoomExisting(false)

        val result = declarer.setPreview(extensionId, room, EMPTY_PREVIEW)

        assertTrue(result.exceptionOrNull() is UnknownChatRoomException)
        assertNull(writer.preview)
    }

    @Test
    fun `a declaration for the room of another extension fails as an unknown room`() = runBlocking<Unit> {
        withRoomExisting(true)

        val result = declarer.setPreview("ProductBot_other.dot", room, EMPTY_PREVIEW)

        assertTrue(result.exceptionOrNull() is UnknownChatRoomException)
    }

    @Test
    fun `a preview is stored in the layout that the core reads`() = runBlocking<Unit> {
        withRoomExisting(true)
        val preview = EMPTY_PREVIEW.copy(timestamp = 5_000uL, pinned = true)

        declarer.setPreview(extensionId, room, preview)

        assertEquals(preview, decodeChatRoomPreview(requireNotNull(writer.preview), ProductRoomRules.layout))
    }

    @Test
    fun `ROOM-CFG-002 the same configuration writes nothing and keeps the generation`() = runBlocking<Unit> {
        withRoomExisting(true)
        writer.config = encodeChatRoomConfig(DEFAULT, ProductRoomRules.layout)

        val decision = declarer.setConfig(extensionId, room, DEFAULT).getOrNull()

        assertEquals(ChatRoomConfigDecision.Unchanged, decision)
        assertEquals(0, writer.generation)
        coVerify(exactly = 0) { chatMessageRepository.deleteAllChatMessages(any()) }
    }

    @Test
    fun `a first declaration of the default configuration changes nothing`() = runBlocking<Unit> {
        withRoomExisting(true)

        assertEquals(ChatRoomConfigDecision.Unchanged, declarer.setConfig(extensionId, room, DEFAULT).getOrNull())
        assertNull(writer.config)
    }

    @Test
    fun `ROOM-CFG-003 a change of reaction details alone is stored and keeps the messages and the preview`() = runBlocking<Unit> {
        withRoomExisting(true)
        writer.preview = byteArrayOf(1)
        val reactionDetails = DEFAULT.copy(reactionDetails = true)

        declarer.setConfig(extensionId, room, reactionDetails)

        assertArrayEquals(encodeChatRoomConfig(reactionDetails, ProductRoomRules.layout), writer.config)
        assertEquals(1, writer.generation)
        assertArrayEquals(byteArrayOf(1), writer.preview)
        coVerify(exactly = 0) { chatMessageRepository.deleteAllChatMessages(any()) }
    }

    // Phones refuse a product source, so the discard branch is reached only by a room that an earlier build stored
    // with `product_source` and that the product now declares as host-stored.
    @Test
    fun `ROOM-CFG-001 a change of product source discards the messages and the preview in the transaction`() = runBlocking<Unit> {
        withRoomExisting(true)
        writer.config = encodeChatRoomConfig(DEFAULT.copy(productSource = true), ProductRoomRules.layout)
        writer.preview = byteArrayOf(1)
        coEvery { chatMessageRepository.deleteAllChatMessages(room) } answers { assertTrue(writer.inTransaction) }

        val decision = declarer.setConfig(extensionId, room, DEFAULT).getOrNull()

        assertTrue(decision is ChatRoomConfigDecision.Store)
        coVerify { chatMessageRepository.deleteAllChatMessages(room) }
        assertNull(writer.preview)
        assertEquals(1, writer.generation)
    }

    @Test
    fun `a product source is unsupported and changes nothing`() = runBlocking<Unit> {
        withRoomExisting(true)

        val decision = declarer.setConfig(extensionId, room, DEFAULT.copy(productSource = true)).getOrNull()

        assertEquals(ChatRoomConfigDecision.Unsupported, decision)
        assertNull(writer.config)
    }

    @Test
    fun `ROOM-DEL-003 deleting a room of the product removes it in the transaction`() = runBlocking<Unit> {
        withRoomExisting(true)
        coEvery { deleteRoomUseCase.invoke(room) } answers { assertTrue(writer.inTransaction) }

        assertEquals(ChatRoomDeleteDecision.DELETE, declarer.deleteRoom(extensionId, room).getOrNull())
        coVerify { deleteRoomUseCase.invoke(room) }
    }

    @Test
    fun `ROOM-DEL-001 deleting an unknown room changes nothing`() = runBlocking<Unit> {
        withRoomExisting(false)

        assertEquals(ChatRoomDeleteDecision.NOTHING_TO_DELETE, declarer.deleteRoom(extensionId, room).getOrNull())
        coVerify(exactly = 0) { deleteRoomUseCase.invoke(any()) }
    }

    @Test
    fun `ROOM-DEL-002 deleting the room of another product changes nothing`() = runBlocking<Unit> {
        withRoomExisting(true)

        assertEquals(ChatRoomDeleteDecision.NOTHING_TO_DELETE, declarer.deleteRoom("ProductBot_other.dot", room).getOrNull())
        coVerify(exactly = 0) { deleteRoomUseCase.invoke(any()) }
    }

    @Test
    fun `metadata renames the room and keeps the description as a declaration`() = runBlocking<Unit> {
        withRoomExisting(true)
        val metadata = ChatRoomMetadataModel(description = "Play", placeholder = null)

        declarer.setMetadata(extensionId, room, "Lobby", null, metadata)

        coVerify { chatRoomRepository.renameRoom(room, "Lobby") }
        coVerify(exactly = 0) { chatRoomRepository.updateRoomMetadata(any(), any()) }
        assertEquals(metadata, writer.metadata)
    }

    @Test
    fun `an icon change replaces the icon of the room with the name`() = runBlocking<Unit> {
        withRoomExisting(true)
        val stored = slot<RoomMetadata>()
        coEvery { chatRoomRepository.updateRoomMetadata(room, capture(stored)) } returns Unit

        declarer.setMetadata(extensionId, room, "Lobby", RoomIconChange("https://example.invalid/icon.png"), EMPTY_METADATA)

        assertEquals("Lobby" to "https://example.invalid/icon.png", stored.captured.name to stored.captured.icon)
    }

    @Test
    fun `an icon change without an icon removes the icon of the room`() = runBlocking<Unit> {
        withRoomExisting(true)
        val stored = slot<RoomMetadata>()
        coEvery { chatRoomRepository.updateRoomMetadata(room, capture(stored)) } returns Unit

        declarer.setMetadata(extensionId, room, "Lobby", RoomIconChange(null), EMPTY_METADATA)

        assertEquals("Lobby" to null, stored.captured.name to stored.captured.icon)
    }

    private fun withRoomExisting(exists: Boolean) {
        coEvery { chatRoomRepository.roomExists(room) } returns exists
    }

    private class FakeDeclarationsWriter : ChatRoomDeclarationsWriter {
        var config: ByteArray? = null
        var generation = 0
        var preview: ByteArray? = null
        var metadata: ChatRoomMetadataModel? = null
        var inTransaction = false

        override suspend fun storedConfig(chatId: ChatId): ByteArray? = config

        override suspend fun setConfig(chatId: ChatId, config: ByteArray) {
            this.config = config
            generation++
        }

        override suspend fun setMetadata(chatId: ChatId, metadata: ChatRoomMetadataModel) {
            this.metadata = metadata
        }

        override suspend fun setPreview(chatId: ChatId, preview: ByteArray) {
            this.preview = preview
        }

        override suspend fun clearPreview(chatId: ChatId) {
            preview = null
        }

        override suspend fun delete(chatId: ChatId) = Unit

        override suspend fun <R> withTransaction(action: suspend () -> R): R {
            inTransaction = true
            try {
                return action()
            } finally {
                inTransaction = false
            }
        }
    }

    private companion object {
        val DEFAULT = ChatRoomConfig(productSource = false, reactionDetails = false)
        val EMPTY_METADATA = ChatRoomMetadataModel(description = null, placeholder = null)
        val EMPTY_PREVIEW = ChatRoomPreview(
            timestamp = null,
            badge = null,
            lastMessage = null,
            lastReaction = null,
            unseenReactions = 0u,
            pinned = false,
            activity = null,
        )
    }
}
