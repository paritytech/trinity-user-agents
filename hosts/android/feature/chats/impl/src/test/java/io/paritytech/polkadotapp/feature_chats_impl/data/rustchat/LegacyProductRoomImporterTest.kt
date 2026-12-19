package io.paritytech.polkadotapp.feature_chats_impl.data.rustchat

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.mockk
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.encodeToByteArray
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.database.dao.ChatMessageDao
import io.paritytech.polkadotapp.database.dao.ChatMessageReactionDao
import io.paritytech.polkadotapp.database.dao.ChatRoomDao
import io.paritytech.polkadotapp.database.dao.MessageRevisionDao
import io.paritytech.polkadotapp.database.model.ChatMessageLocal
import io.paritytech.polkadotapp.database.model.ChatMessageReactionLocal
import io.paritytech.polkadotapp.database.model.ChatRoomLocal
import io.paritytech.polkadotapp.database.model.MessageRevisionLocal
import io.paritytech.polkadotapp.feature_chats_api.domain.LegacyProductChatSource
import io.paritytech.polkadotapp.feature_chats_api.domain.LegacyProductRoomFooter
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductsMessageContent
import io.paritytech.polkadotapp.feature_chats_api.domain.model.productChatExtensionId
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.CustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.RealMessageRevisionRepository
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.scale.ChatMessageContentLocal
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.scale.RichTextContentLocal
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.toLocal
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.truapi.ChatCustomMessage
import uniffi.truapi.ChatImportOutcome
import uniffi.truapi.ChatMessageAuthor
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ImageSource
import uniffi.truapi.ImportedProductRoom
import uniffi.truapi.LegacyRoomOwnership
import uniffi.truapi.NativeChatMessage
import uniffi.truapi.NativeChatRevision
import uniffi.truapi.NativeChatStore
import uniffi.truapi.ProductId
import uniffi.truapi.openChatStore
import java.util.Base64

/**
 * Reads a synthetic native Room v81 product room into the real Rust store over a temp file, and
 * checks the import keeps ids, bodies, order, reactions, unread state, icon, the native card
 * footer, and the latest text and one revision of edited messages. Runs on the JVM against the
 * generated bindings and the built host cdylib.
 */
class LegacyProductRoomImporterTest {
    @get:Rule
    val tempFolder = TemporaryFolder()

    private val productId = ProductId.parse("dim2.dot").getOrThrow()
    private val extensionId = productChatExtensionId(productId)
    private val roomId = "lobby"
    private val roomChatId = ChatId.forExtensionRoom(extensionId, roomId)
    private val roomBytes = roomChatId.value.value
    private val pngBytes = PNG_SIGNATURE + byteArrayOf(0, 0, 0, 0)

    private val chatRoomDao: ChatRoomDao = mockk()
    private val chatMessageDao: ChatMessageDao = mockk()
    private val chatMessageReactionDao: ChatMessageReactionDao = mockk()
    private val messageRevisionDao: MessageRevisionDao = mockk()
    private var productName: String? = "Dim2"

    private var malformedFooterRoom: String? = null

    private val source = object : LegacyProductChatSource {
        override fun roomFooter(productId: ProductId, roomId: String): LegacyProductRoomFooter =
            when {
                roomId == malformedFooterRoom -> LegacyProductRoomFooter.Malformed
                roomId == this@LegacyProductRoomImporterTest.roomId -> LegacyProductRoomFooter.Stored(
                    ChatRoomFooter.Card(ChatCustomMessage("register", byteArrayOf(1, 2, 3)))
                )
                else -> LegacyProductRoomFooter.Missing
            }

        override suspend fun productName(productId: ProductId): String? = this@LegacyProductRoomImporterTest.productName
    }

    @Test
    fun `a populated native product room imports with its ids, bodies, unread state, icon and footer`() = runTest {
        val room = ChatRoomLocal(
            id = roomBytes,
            createdAt = 1_000L,
            name = "Lobby",
            icon = "data:image/png;base64," + Base64.getEncoder().encodeToString(pngBytes),
        )
        val messages = listOf(
            message(
                id = "user-1",
                origin = origin(ChatMessageLocal.OriginType.USER),
                status = ChatMessageLocal.Status.IS_READ,
                type = ChatMessageLocal.Type.TEXT,
                content = textContent("hello"),
                timestamp = 100,
                sortOrder = 1,
                searchable = "hello",
            ),
            message(
                id = "product-2",
                origin = origin(ChatMessageLocal.OriginType.MIDDLEWARE, extensionId),
                status = ChatMessageLocal.Status.NEW,
                type = ChatMessageLocal.Type.CUSTOM,
                content = customContent("poll", byteArrayOf(9, 8), "A poll"),
                timestamp = 200,
                sortOrder = 2,
                replyTo = "user-1",
                searchable = "A poll",
            ),
            message(
                id = "other-3",
                origin = origin(ChatMessageLocal.OriginType.CONTACT, ByteArray(32) { 7 }),
                status = ChatMessageLocal.Status.NEW,
                type = ChatMessageLocal.Type.TEXT,
                content = textContent("other"),
                timestamp = 300,
                sortOrder = 3,
                searchable = "other",
            ),
        )
        val reactions = listOf(
            reaction("product-2", "👍", origin(ChatMessageLocal.OriginType.USER)),
            reaction("product-2", "❤️", origin(ChatMessageLocal.OriginType.MIDDLEWARE, extensionId)),
            reaction("product-2", "😂", origin(ChatMessageLocal.OriginType.CONTACT, ByteArray(32) { 7 })),
        )
        coEvery { chatRoomDao.getAllRooms() } returns listOf(
            room,
            // A DM room and a roomless extension chat are left out of the product import.
            ChatRoomLocal(id = ByteArray(32) { 9 }, createdAt = 1, name = "DM", icon = null),
            ChatRoomLocal(id = ChatId.forExtension("OtherExtension").value.value, createdAt = 1, name = "Other", icon = null),
        )
        coEvery { messageRevisionDao.getRevisionsForChat(any()) } returns emptyList()
        coEvery { chatMessageDao.getMessagesForImport(any()) } returns emptyList()
        coEvery { chatMessageDao.getMessagesForImport(roomBytes) } returns messages
        coEvery { chatMessageReactionDao.getReactionsForMessages(any()) } returns reactions

        val store = openChatStore(dbPath())
        val report = importer().importAll(store)

        assertEquals(mapOf(LegacyRoomKey(productId.value, roomId) to LegacyRoomOwnership.IMPORTED), report.ownership)
        val importedRoom = store.room(productId, roomId)
        assertNotNull(importedRoom)
        assertEquals("Lobby", importedRoom!!.name)
        val icon = importedRoom.icon as ImageSource.Inline
        assertTrue(icon.v1.contentEquals(pngBytes))
        val footer = importedRoom.footer as ChatRoomFooter.Card
        assertEquals("register", footer.v1.messageType)
        assertTrue(footer.v1.payload.contentEquals(byteArrayOf(1, 2, 3)))

        val stored = store.messages(productId, roomId, null, null)
        assertEquals(listOf("user-1", "product-2", "other-3"), stored.map { it.messageId })
        assertEquals(ChatMessageAuthor.USER, stored[0].author)
        assertEquals("user", stored[0].origin.participantId)
        assertEquals(ChatMessageStatus.READ, stored[0].status)
        assertFalse(stored[0].unread)

        assertEquals(ChatMessageAuthor.PRODUCT, stored[1].author)
        assertEquals("product", stored[1].origin.participantId)
        assertEquals("user-1", stored[1].replyTo)
        assertTrue(stored[1].unread)
        val custom = stored[1].body as ChatMessageBody.Custom
        assertEquals("poll", custom.message.messageType)
        assertTrue(custom.message.payload.contentEquals(byteArrayOf(9, 8)))
        assertEquals("A poll", custom.alt)
        assertEquals(
            setOf("😂" to 1, "❤️" to 1, "👍" to 1),
            stored[1].reactions.map { it.emoji to it.count.toInt() }.toSet(),
        )
        assertTrue(stored[1].reactions.first { it.emoji == "👍" }.reactedByUser)
        assertTrue(stored[1].reactions.first { it.emoji == "❤️" }.unseen)

        assertEquals(ChatMessageAuthor.OTHER, stored[2].author)
        assertEquals("other", stored[2].origin.participantId)
        assertTrue(stored[2].unread)

        // Unread count and unseen reaction flag drive the chat list badge.
        assertEquals(2, importedRoom.unseenCount.toInt())
        assertTrue(importedRoom.unseenReaction)

        // A second pass is a no-op and cannot duplicate rows.
        val second = importer().importAll(store)
        assertEquals(mapOf(LegacyRoomKey(productId.value, roomId) to LegacyRoomOwnership.IMPORTED), second.ownership)
        assertEquals(3, store.messages(productId, roomId, null, null).size)
        // The import marker skips decoding the legacy messages again.
        coVerify(exactly = 1) { chatMessageDao.getMessagesForImport(roomBytes) }
        assertEquals(
            ChatImportOutcome.ALREADY_IMPORTED,
            store.importProductRoom(
                ImportedProductRoom(
                    productId = productId,
                    roomId = roomId,
                    name = "Lobby",
                    icon = null,
                    footer = ChatRoomFooter.TextInput,
                    createdAt = 1uL,
                    messages = emptyList(),
                )
            ),
        )
    }

    @Test
    fun `edited user messages import with their latest text and the revision it replaced`() = runTest {
        // Rows as the app's writers keep them: ChatEngine.editMessage saves a revision through the revision
        // repository and sends the edit as a user message, which Room keeps as an EDITED row.
        val savedRevisions = mutableListOf<MessageRevisionLocal>()
        coEvery { messageRevisionDao.insert(capture(savedRevisions)) } returns Unit
        coEvery { messageRevisionDao.getRevisionsForChat(roomBytes) } answers { savedRevisions.toList() }
        val revisionRepository = RealMessageRevisionRepository(messageRevisionDao)
        val decoder = mockk<CustomContentDecoder>()
        val rows = mutableListOf<ChatMessageLocal>()
        fun keep(message: ChatMessage) {
            rows += message.toLocal(decoder).withSortOrder(rows.size + 1L)
        }
        fun userText(id: String, text: String, at: Long, replyTo: String? = null) = ChatMessage(
            id = id,
            chatId = roomChatId,
            timestamp = at,
            origin = ChatMessageOrigin.User,
            content = ChatMessage.Content.Text(text),
            status = ChatMessage.Status.IS_DELIVERED,
            sortOrder = null,
            replyToMessageId = replyTo,
        )
        suspend fun edit(messageId: String, text: String, at: Long) {
            val content = ChatMessage.Content.RichText(text, emptyList())
            revisionRepository.saveRevision(messageId, content, roomChatId, at, decoder)
            keep(
                ChatMessage(
                    id = "edit-$at",
                    chatId = roomChatId,
                    timestamp = at + 1,
                    origin = ChatMessageOrigin.User,
                    content = ChatMessage.Content.Edited(messageId, content),
                    status = ChatMessage.Status.IS_DELIVERED,
                    sortOrder = null,
                )
            )
        }

        keep(
            ChatMessage(
                id = "welcome",
                chatId = roomChatId,
                timestamp = 1_000,
                origin = ChatMessageOrigin.Extension(extensionId),
                content = ChatMessage.Content.Text("Pick a time"),
                status = ChatMessage.Status.IS_READ,
                sortOrder = null,
            )
        )
        keep(userText("answer", "first", 2_000))
        edit("answer", "second", 3_000)
        edit("answer", "third", 4_000)
        edit("answer", "fourth", 5_000)
        rows += message(
            id = "card",
            origin = origin(ChatMessageLocal.OriginType.MIDDLEWARE, extensionId),
            status = ChatMessageLocal.Status.NEW,
            type = ChatMessageLocal.Type.CUSTOM,
            content = customContent("game", byteArrayOf(4, 2), "Game ended"),
            timestamp = 6_000,
            sortOrder = rows.size + 1L,
            searchable = "Game ended",
        )
        keep(userText("thanks", "thanks", 7_000, replyTo = "answer"))
        keep(userText("typo", "helo", 8_000))
        edit("typo", "hello", 9_000)

        coEvery { chatRoomDao.getAllRooms() } returns listOf(ChatRoomLocal(roomBytes, 1_000L, "Lobby", null))
        coEvery { chatMessageDao.getMessagesForImport(roomBytes) } returns rows
        coEvery { chatMessageReactionDao.getReactionsForMessages(any()) } returns listOf(
            reaction("card", "🎲", origin(ChatMessageLocal.OriginType.MIDDLEWARE, extensionId)),
        )

        val store = openChatStore(dbPath())
        val report = importer().importAll(store)

        assertEquals(mapOf(LegacyRoomKey(productId.value, roomId) to LegacyRoomOwnership.IMPORTED), report.ownership)
        val imported = store.messages(productId, roomId, null, null)
        assertEquals(
            listOf(
                ImportedState("welcome", "Pick a time", null, null),
                ImportedState("answer", "fourth", 5_000uL, NativeChatRevision(ChatMessageBody.Text("third"), 4_000uL)),
                ImportedState("card", null, null, null),
                ImportedState("thanks", "thanks", null, null),
                ImportedState("typo", "hello", 9_000uL, NativeChatRevision(ChatMessageBody.Text("helo"), null)),
            ),
            imported.map { it.importedState() },
        )
        assertEquals(2_000uL, imported[1].timestamp)
        assertEquals("answer", imported[3].replyToMessageId)
        assertTrue(imported[2].unread)
        assertTrue(imported[2].reactions.single().unseen)
        val room = store.room(productId, roomId)!!
        // The product's card stays the footer: the import does not put a text input in its place.
        assertEquals("register", (room.footer as ChatRoomFooter.Card).v1.messageType)
        assertEquals("hello", (room.lastMessage!!.body as ChatMessageBody.Text).text)
        assertEquals(1, room.unseenCount.toInt())

        // The room stays writable: a later edit keeps the imported text as its one revision.
        val reedited = store.editUserMessage(productId, roomId, "answer", "fifth", 10_000uL)
        assertEquals(
            ImportedState("answer", "fifth", 10_000uL, NativeChatRevision(ChatMessageBody.Text("fourth"), 5_000uL)),
            reedited.importedState(),
        )

        // A reopen keeps the room, and a later launch neither reads nor duplicates the legacy rows.
        val current = store.messages(productId, roomId, null, null).map { it.importedState() }
        store.closeDatabase()
        val reopened = openChatStore(dbPath())
        assertEquals(
            LegacyRoomOwnership.IMPORTED,
            importer().importAll(reopened).ownership[LegacyRoomKey(productId.value, roomId)],
        )
        assertEquals(current, reopened.messages(productId, roomId, null, null).map { it.importedState() })
        coVerify(exactly = 1) { chatMessageDao.getMessagesForImport(roomBytes) }
        reopened.closeDatabase()
    }

    @Test
    fun `edits the store cannot keep leave the room native and store nothing`() = runTest {
        val revisedCard = "revised-card"
        val revisedCardChatId = ChatId.forExtensionRoom(extensionId, revisedCard)
        val missingTarget = "missing-target"
        val missingTargetChatId = ChatId.forExtensionRoom(extensionId, missingTarget)
        val productEdit = "product-edit"
        val productEditChatId = ChatId.forExtensionRoom(extensionId, productEdit)
        coEvery { chatRoomDao.getAllRooms() } returns listOf(
            ChatRoomLocal(revisedCardChatId.value.value, 1, "Card", null),
            ChatRoomLocal(missingTargetChatId.value.value, 1, "Missing", null),
            ChatRoomLocal(productEditChatId.value.value, 1, "Product edit", null),
        )
        // Only the user's text can be edited: a revision of a product card cannot be kept.
        coEvery { chatMessageDao.getMessagesForImport(revisedCardChatId.value.value) } returns listOf(
            message(
                id = "card-1",
                chatId = revisedCardChatId.value.value,
                origin = origin(ChatMessageLocal.OriginType.MIDDLEWARE, extensionId),
                status = ChatMessageLocal.Status.IS_READ,
                type = ChatMessageLocal.Type.CUSTOM,
                content = customContent("game", byteArrayOf(1), "Card"),
                timestamp = 10,
                sortOrder = 1,
            )
        )
        coEvery { messageRevisionDao.getRevisionsForChat(revisedCardChatId.value.value) } returns listOf(
            revision("card-1", "changed", 20, revisedCardChatId.value.value),
        )
        // A revision of a message the room does not hold.
        coEvery { chatMessageDao.getMessagesForImport(missingTargetChatId.value.value) } returns emptyList()
        coEvery { messageRevisionDao.getRevisionsForChat(missingTargetChatId.value.value) } returns listOf(
            revision("elsewhere", "changed", 20, missingTargetChatId.value.value),
        )
        // An edit event from the product, which the legacy hosts never wrote.
        coEvery { chatMessageDao.getMessagesForImport(productEditChatId.value.value) } returns listOf(
            message(
                id = "product-edit-1",
                chatId = productEditChatId.value.value,
                origin = origin(ChatMessageLocal.OriginType.MIDDLEWARE, extensionId),
                status = ChatMessageLocal.Status.NEW,
                type = ChatMessageLocal.Type.EDITED,
                content = textContent("changed"),
                timestamp = 10,
                sortOrder = 1,
            )
        )
        coEvery { messageRevisionDao.getRevisionsForChat(productEditChatId.value.value) } returns emptyList()
        coEvery { chatMessageReactionDao.getReactionsForMessages(any()) } returns emptyList()

        val store = openChatStore(dbPath())
        val report = importer().importAll(store)

        assertEquals(
            mapOf(
                LegacyRoomKey(productId.value, revisedCard) to LegacyRoomOwnership.BLOCKED,
                LegacyRoomKey(productId.value, missingTarget) to LegacyRoomOwnership.BLOCKED,
                LegacyRoomKey(productId.value, productEdit) to LegacyRoomOwnership.BLOCKED,
            ),
            report.ownership,
        )
        assertTrue(store.listRooms(productId).isEmpty())
    }

    @Test
    fun `a room without a name falls back to the product name`() = runTest {
        val roomId = "unnamed"
        val chatId = ChatId.forExtensionRoom(extensionId, roomId)
        coEvery { chatRoomDao.getAllRooms() } returns listOf(
            ChatRoomLocal(id = chatId.value.value, createdAt = 1, name = null, icon = null)
        )
        coEvery { messageRevisionDao.getRevisionsForChat(chatId.value.value) } returns emptyList()
        coEvery { chatMessageDao.getMessagesForImport(chatId.value.value) } returns emptyList()
        coEvery { chatMessageReactionDao.getReactionsForMessages(any()) } returns emptyList()
        productName = "Dim2"

        val store = openChatStore(dbPath())
        val report = importer().importAll(store)

        assertEquals(mapOf(LegacyRoomKey(productId.value, roomId) to LegacyRoomOwnership.IMPORTED), report.ownership)
        assertEquals("Dim2", store.room(productId, roomId)?.name)
    }

    @Test
    fun `an unrecorded failure aborts initialization rather than allowing a second owner`() = runTest {
        val store = mockk<NativeChatStore>()
        val failure = IllegalStateException("block failed")
        coEvery { chatRoomDao.getAllRooms() } returns listOf(ChatRoomLocal(roomBytes, 1, "Lobby", null))
        coEvery { store.legacyRoomOwnership(productId, roomId) } returns LegacyRoomOwnership.UNKNOWN
        coEvery { store.markLegacyRoomPending(productId, roomId) } returns Unit
        coEvery { chatMessageDao.getMessagesForImport(roomBytes) } returns listOf(
            message(
                id = "bad-1",
                origin = origin(ChatMessageLocal.OriginType.USER),
                status = ChatMessageLocal.Status.IS_READ,
                type = ChatMessageLocal.Type.TEXT,
                content = byteArrayOf(1, 2),
                timestamp = 10,
                sortOrder = 1,
            )
        )
        coEvery { messageRevisionDao.getRevisionsForChat(roomBytes) } returns emptyList()
        coEvery { chatMessageReactionDao.getReactionsForMessages(any()) } returns emptyList()
        coEvery { store.blockLegacyRoom(productId, roomId) } throws failure

        assertEquals(failure, runCatching { importer().importAll(store) }.exceptionOrNull())
    }

    @Test
    fun `an ambiguous port stays native and cannot become another product's history`() = runTest {
        val local = ProductId.parse("localhost:3000").getOrThrow()
        val bare = ProductId.parse("localhost").getOrThrow()
        val legacy = ChatId.forExtensionRoom("ProductBot_localhost:3000", "lobby")
        coEvery { chatRoomDao.getAllRooms() } returns listOf(ChatRoomLocal(legacy.value.value, 1, "Lobby", null))
        val store = openChatStore(dbPath())
        importer().importAll(store)
        assertEquals(LegacyRoomOwnership.BLOCKED, store.legacyRoomOwnership(local, "lobby"))
        assertEquals(LegacyRoomOwnership.BLOCKED, store.legacyRoomOwnership(bare, "3000:lobby"))
        val extension = productChatExtensionId(local)
        assertTrue(ChatId.forExtensionRoom(extension, "a:b").isExtensionChat(extension))
        coVerify(exactly = 0) { chatMessageDao.getMessagesForImport(any()) }
    }

    @Test
    fun `a corrupt legacy room stays native and does not suppress other rooms or DMs`() = runTest {
        val badRoomId = "broken"
        val badChatId = ChatId.forExtensionRoom(extensionId, badRoomId)
        val badRoom = ChatRoomLocal(id = badChatId.value.value, createdAt = 1, name = "Broken", icon = null)
        val goodRoomId = "lobby"
        val goodRoom = ChatRoomLocal(id = roomChatId.value.value, createdAt = 1, name = "Lobby", icon = null)
        val dmRoom = ChatRoomLocal(id = ByteArray(32) { 9 }, createdAt = 1, name = "Alice", icon = null)

        coEvery { chatRoomDao.getAllRooms() } returns listOf(badRoom, goodRoom, dmRoom)
        coEvery { messageRevisionDao.getRevisionsForChat(any()) } returns emptyList()
        coEvery { chatMessageDao.getMessagesForImport(badChatId.value.value) } returns listOf(
            message(
                id = "bad-1",
                chatId = badChatId.value.value,
                origin = origin(ChatMessageLocal.OriginType.USER),
                status = ChatMessageLocal.Status.IS_READ,
                type = ChatMessageLocal.Type.TEXT,
                content = byteArrayOf(1, 2),
                timestamp = 10,
                sortOrder = 1,
                searchable = "bad",
            )
        )
        coEvery { chatMessageDao.getMessagesForImport(roomBytes) } returns emptyList()
        coEvery { chatMessageReactionDao.getReactionsForMessages(any()) } returns emptyList()

        val store = openChatStore(dbPath())
        val report = importer().importAll(store)

        assertEquals(
            mapOf(
                LegacyRoomKey(productId.value, badRoomId) to LegacyRoomOwnership.BLOCKED,
                LegacyRoomKey(productId.value, goodRoomId) to LegacyRoomOwnership.IMPORTED,
            ),
            report.ownership,
        )
        assertEquals(
            LegacyRoomOwnership.BLOCKED,
            store.legacyRoomOwnership(productId, badRoomId),
        )
        assertEquals(
            LegacyRoomOwnership.IMPORTED,
            store.legacyRoomOwnership(productId, goodRoomId),
        )
        assertNull(store.room(productId, badRoomId))
        assertNotNull(store.room(productId, goodRoomId))
        assertEquals(listOf(goodRoomId), store.listRooms(productId).map { it.roomId })

        // The failed room is remembered: a restart neither reads it again nor
        // lets it be created in the Rust store.
        store.closeDatabase()
        val reopened = openChatStore(dbPath())
        val second = importer().importAll(reopened)
        assertEquals(
            mapOf(
                LegacyRoomKey(productId.value, badRoomId) to LegacyRoomOwnership.BLOCKED,
                LegacyRoomKey(productId.value, goodRoomId) to LegacyRoomOwnership.IMPORTED,
            ),
            second.ownership,
        )
        coVerify(exactly = 1) { chatMessageDao.getMessagesForImport(badChatId.value.value) }
        assertNull(reopened.room(productId, badRoomId))
        reopened.closeDatabase()
    }

    private fun importer() = LegacyProductRoomImporter(
        chatRoomDao, chatMessageDao, chatMessageReactionDao, messageRevisionDao, source,
    )

    private fun message(
        id: String,
        origin: ChatMessageLocal.Origin,
        status: ChatMessageLocal.Status,
        type: ChatMessageLocal.Type,
        content: ByteArray,
        timestamp: Long,
        sortOrder: Long,
        searchable: String = "",
        replyTo: String? = null,
        chatId: ByteArray = roomBytes,
    ) = ChatMessageLocal(
        id = id,
        chatId = chatId,
        timestamp = timestamp,
        updatedAt = timestamp,
        sortOrder = sortOrder,
        origin = origin,
        status = status,
        type = type,
        searchableContent = searchable,
        content = content,
        replyToMessageId = replyTo,
        isInternal = false,
    )

    private data class ImportedState(
        val messageId: String,
        val text: String?,
        val editedAt: ULong?,
        val revision: NativeChatRevision?,
    )

    private fun NativeChatMessage.importedState() =
        ImportedState(messageId, (body as? ChatMessageBody.Text)?.text, editedAt, revision)

    private fun ChatMessageLocal.withSortOrder(order: Long) = ChatMessageLocal(
        id = id,
        chatId = chatId,
        timestamp = timestamp,
        updatedAt = updatedAt,
        sortOrder = order,
        origin = origin,
        status = status,
        type = type,
        searchableContent = searchableContent,
        content = content,
        replyToMessageId = replyToMessageId,
        isInternal = isInternal,
    )

    private fun revision(messageId: String, text: String, timestamp: Long, chatId: ByteArray) = MessageRevisionLocal(
        messageId = messageId,
        type = ChatMessageLocal.Type.RICH_TEXT,
        content = BinaryScale.encodeToByteArray<ChatMessageContentLocal>(
            ChatMessageContentLocal.RichText(RichTextContentLocal(text, null))
        ),
        chatId = chatId,
        timestamp = timestamp,
    )

    private fun reaction(messageId: String, emoji: String, origin: ChatMessageLocal.Origin) =
        ChatMessageReactionLocal(
            messageId = messageId,
            emoji = emoji,
            origin = origin,
            chatId = roomBytes,
            timestamp = 200,
        )

    private fun origin(type: ChatMessageLocal.OriginType, key: ByteArray? = null) =
        ChatMessageLocal.Origin(type = type, key = key)

    private fun origin(type: ChatMessageLocal.OriginType, key: String) =
        origin(type, key.encodeToByteArray())

    private fun textContent(text: String): ByteArray =
        BinaryScale.encodeToByteArray<ChatMessageContentLocal>(ChatMessageContentLocal.Text(text))

    private fun customContent(messageType: String, payload: ByteArray, alt: String): ByteArray {
        val raw = BinaryScale.encodeToByteArray(
            ProductsMessageContent.serializer(),
            ProductsMessageContent(messageType, payload.toDataByteArray(), alt),
        )
        return BinaryScale.encodeToByteArray<ChatMessageContentLocal>(ChatMessageContentLocal.Custom(extensionId, raw))
    }

    private fun dbPath(): String = tempFolder.root.resolve("chat.sqlite3").absolutePath

    private companion object {
        val PNG_SIGNATURE = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)
    }

    @Test
    fun `a malformed legacy footer is left native read-only instead of silently becoming a text input`() = runTest {
        val badId = "footer-broken"
        val badChatId = ChatId.forExtensionRoom(extensionId, badId)
        val badRoom = ChatRoomLocal(id = badChatId.value.value, createdAt = 1, name = "Broken footer", icon = null)
        malformedFooterRoom = badId
        coEvery { chatRoomDao.getAllRooms() } returns listOf(badRoom)
        coEvery { messageRevisionDao.getRevisionsForChat(badChatId.value.value) } returns emptyList()
        coEvery { chatMessageDao.getMessagesForImport(badChatId.value.value) } returns emptyList()
        coEvery { chatMessageReactionDao.getReactionsForMessages(any()) } returns emptyList()

        val store = openChatStore(dbPath())
        val report = importer().importAll(store)

        assertEquals(mapOf(LegacyRoomKey(productId.value, badId) to LegacyRoomOwnership.BLOCKED), report.ownership)
        assertEquals(LegacyRoomOwnership.BLOCKED, store.legacyRoomOwnership(productId, badId))
        assertNull(store.room(productId, badId))
        assertFalse(store.placeRoom(productId, badId, "Again"))
    }

    @Test
    fun `a transient failure leaves a pending marker and imports once on the next launch`() = runTest {
        val retryId = "recover"
        val retryChatId = ChatId.forExtensionRoom(extensionId, retryId)
        val retryRoom = ChatRoomLocal(id = retryChatId.value.value, createdAt = 1, name = "Recover", icon = null)
        coEvery { chatRoomDao.getAllRooms() } returns listOf(retryRoom)
        coEvery { messageRevisionDao.getRevisionsForChat(retryChatId.value.value) } returns emptyList()
        coEvery { chatMessageDao.getMessagesForImport(retryChatId.value.value) } throws RuntimeException("busy")
        coEvery { chatMessageReactionDao.getReactionsForMessages(any()) } returns emptyList()

        val store = openChatStore(dbPath())
        val first = importer().importAll(store)
        assertEquals(mapOf(LegacyRoomKey(productId.value, retryId) to LegacyRoomOwnership.PENDING), first.ownership)
        assertEquals(LegacyRoomOwnership.PENDING, store.legacyRoomOwnership(productId, retryId))
        assertNull(store.room(productId, retryId))
        assertFalse(store.placeRoom(productId, retryId, "Duplicate"))

        // A later launch recovers the same room without a duplicate.
        coEvery { chatMessageDao.getMessagesForImport(retryChatId.value.value) } returns emptyList()
        val second = importer().importAll(store)
        assertEquals(mapOf(LegacyRoomKey(productId.value, retryId) to LegacyRoomOwnership.IMPORTED), second.ownership)
        assertEquals(LegacyRoomOwnership.IMPORTED, store.legacyRoomOwnership(productId, retryId))
        assertNotNull(store.room(productId, retryId))
        assertEquals(listOf(retryId), store.listRooms(productId).map { it.roomId })

        val third = importer().importAll(store)
        assertEquals(mapOf(LegacyRoomKey(productId.value, retryId) to LegacyRoomOwnership.IMPORTED), third.ownership)
        assertEquals(1, store.listRooms(productId).size)
    }

    @Test
    fun `a deleted imported room stays a tombstone and is not imported again`() = runTest {
        coEvery { chatRoomDao.getAllRooms() } returns listOf(ChatRoomLocal(id = roomBytes, 1, "Lobby", null))
        coEvery { messageRevisionDao.getRevisionsForChat(roomBytes) } returns emptyList()
        coEvery { chatMessageDao.getMessagesForImport(roomBytes) } returns emptyList()
        coEvery { chatMessageReactionDao.getReactionsForMessages(any()) } returns emptyList()

        val store = openChatStore(dbPath())
        assertEquals(LegacyRoomOwnership.IMPORTED, importer().importAll(store).ownership[LegacyRoomKey(productId.value, roomId)])
        assertTrue(store.deleteRoom(productId, roomId))
        assertNull(store.room(productId, roomId))

        val second = importer().importAll(store)
        assertEquals(mapOf(LegacyRoomKey(productId.value, roomId) to LegacyRoomOwnership.IMPORTED), second.ownership)
        assertEquals(LegacyRoomOwnership.IMPORTED, store.legacyRoomOwnership(productId, roomId))
        assertNull(store.room(productId, roomId))
    }
}
