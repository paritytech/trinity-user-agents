package io.paritytech.polkadotapp.feature_chats_impl.data.rustchat

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductsMessageContent
import io.paritytech.polkadotapp.feature_chats_api.domain.model.productChatExtensionId
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MessageNotSentError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MessageRefusedError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.QuotedMessageUnavailableError
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatMessageSearchHit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.truapi.ChatCustomBody
import uniffi.truapi.ChatCustomMessage
import uniffi.truapi.ChatImportOutcome
import uniffi.truapi.ChatMessageAuthor
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ChatStoreException
import uniffi.truapi.ImportedChatMessage
import uniffi.truapi.ImportedChatReaction
import uniffi.truapi.ImportedProductRoom
import uniffi.truapi.LegacyRoomOwnership
import uniffi.truapi.NativeChatMessage
import uniffi.truapi.NativeChatRoom
import uniffi.truapi.NativeChatStore
import uniffi.truapi.ProductId
import uniffi.truapi.openChatStore
import java.io.File
import kotlin.reflect.KClass
import kotlin.time.Duration.Companion.seconds

/**
 * Exercises the product-room reader against the real Rust store over a temp SQLite file: a
 * conversation round trip, a card footer across a reopen, deletion, and search/mark-seen.
 */
class RustProductChatReaderTest {
    @get:Rule
    val tempFolder = TemporaryFolder()

    private val productId = ProductId.parse("dim2.dot").getOrThrow()
    private val extensionId = productChatExtensionId(productId)
    private val roomId = "lobby"
    private val chatId = ChatId.forExtensionRoom(extensionId, roomId)

    @Test
    fun `a store without a signed in account exposes no failed send actions`() = runBlocking<Unit> {
        val store = openStore("outbox.sqlite3")
        store.importProductRoom(room(messages = emptyList()))
        val reader = RustProductChatReader(FakeAccess(store))
        val ref = checkNotNull(reader.ref(chatId))

        assertTrue(reader.failedSendsFlow(ref).first().isEmpty())
        assertEquals(
            listOf(false, false, false),
            listOf(
                reader.retryFailedSend(ref, "one"),
                reader.sendFailedTextAgain(ref, "one"),
                reader.discardFailedSend(ref, "one"),
            ),
        )
        store.closeDatabase()
    }

    @Test
    fun `ordinary conversation flow reads the store, replies, marks seen and searches`() = runTest {
        val store = openStore("conversation.sqlite3")
        store.importProductRoom(
            room(
                messages = listOf(
                    imported(
                        messageId = "product-1",
                        author = ChatMessageAuthor.PRODUCT,
                        originParticipantId = "product",
                        timestamp = 100uL,
                        body = ChatMessageBody.Text("hi"),
                        status = ChatMessageStatus.SENT,
                        order = 1,
                        unread = true,
                    )
                )
            )
        )
        val access = FakeAccess(store)
        val reader = RustProductChatReader(access)
        val ref = reader.ref(chatId)
        assertEquals(roomId, ref?.roomId)
        assertNull(reader.ref(ChatId.fromRawValue(ByteArray(32) { 5 })))

        val summary = reader.summariesFlow(listOf(extensionId)).first()
        assertEquals(listOf(chatId), summary.map { it.chatId })
        assertEquals(1, summary.single().unseenCount)
        assertEquals("Lobby", summary.single().roomMetadata.name)
        assertEquals(null, summary.single().lastMessageSortOrder)

        val initial = reader.messagesFlow(chatId, checkNotNull(ref)).first()
        assertEquals(listOf("product-1"), initial.map { it.id })
        assertEquals(extensionId, (initial.single().origin as ChatMessageOrigin.Extension).extensionId)
        assertEquals(ChatMessage.Status.NEW, initial.single().status)
        assertEquals("hi", (initial.single().content as ChatMessage.Content.Text).text)

        val userPost = ChatMessage(
            id = "user-1",
            chatId = chatId,
            timestamp = 200,
            origin = ChatMessageOrigin.User,
            content = ChatMessage.Content.Text("hello"),
            status = ChatMessage.Status.IS_DELIVERED,
            sortOrder = null,
            replyToMessageId = "product-1",
        )
        val saved = reader.appendUserMessage(chatId, checkNotNull(ref), userPost)
        assertTrue("a room that did not register for user actions keeps MessagePosted", saved.hostPostsToProduct)
        assertEquals("user-1", saved.message.id)
        assertEquals("product-1", saved.message.replyToMessageId)

        val messages = reader.messagesFlow(chatId, checkNotNull(ref)).first()
        assertEquals(listOf("user-1", "product-1"), messages.map { it.id })
        assertEquals("product-1", messages.first().replyToMessageId)
        assertEquals(ChatMessage.Status.IS_SENT, messages.first().status)

        reader.markSeenForMessageIds(checkNotNull(ref), listOf("product-1"))
        assertEquals(0, store.room(productId, roomId)!!.unseenCount.toInt())
        val seen = reader.messagesFlow(chatId, checkNotNull(ref)).first()
        assertEquals(ChatMessage.Status.IS_READ, seen.last().status)

        val hits: List<ChatMessageSearchHit> = reader.searchHits("hello", listOf(chatId))
        assertEquals(1, hits.size)
        assertEquals("user-1", hits.single().messageId)
        assertEquals("hello", hits.single().snippet)
        assertEquals(chatId, hits.single().chatId)
    }

    @Test
    fun `seeing reactions and a later visible message leaves an offscreen message unread regardless of clock order`() = runTest {
        val store = openStore("seen.sqlite3")
        val first = imported("first", ChatMessageAuthor.PRODUCT, "product", 500uL, ChatMessageBody.Text("first"), ChatMessageStatus.SENT, 1, true)
        val last = first.copy(
            messageId = "last",
            order = 2,
            timestamp = 1uL,
            reactions = listOf(ImportedChatReaction("other", "👍", false)),
        )
        store.importProductRoom(room(messages = listOf(first, last)))
        val reader = RustProductChatReader(FakeAccess(store))
        val ref = checkNotNull(reader.ref(chatId))
        reader.markHiddenSeen(ref)
        val summary = checkNotNull(store.room(productId, roomId))
        assertEquals(2u to false, summary.unseenCount to summary.unseenReaction)
        reader.markSeenForMessageIds(ref, listOf("last"))
        assertEquals(listOf("first"), store.messages(productId, roomId, null, null).filter { it.unread }.map { it.messageId })
    }

    @Test
    fun `room messages refresh when the store commits`() = runBlocking {
        val store = openStore("refresh.sqlite3")
        store.importProductRoom(room(messages = emptyList()))
        val reader = RustProductChatReader(FakeAccess(store))
        val ref = checkNotNull(reader.ref(chatId))

        val emissions = mutableListOf<List<ChatMessage>>()
        val job = launch(Dispatchers.Default) {
            reader.messagesFlow(chatId, ref).take(2).collect { messages -> emissions += messages }
        }
        withTimeout(5.seconds) { while (emissions.size < 1) delay(10) }
        assertEquals(listOf(0), emissions.map { it.size })

        reader.appendUserMessage(
            chatId,
            ref,
            ChatMessage(
                id = "user-2",
                chatId = chatId,
                timestamp = 50,
                origin = ChatMessageOrigin.User,
                content = ChatMessage.Content.Text("later"),
                status = ChatMessage.Status.IS_SENT,
                sortOrder = null,
            ),
        )
        withTimeout(5.seconds) { while (emissions.size < 2) delay(10) }
        job.cancel()

        assertEquals(listOf(0, 1), emissions.map { it.size })
        assertEquals("later", (emissions.last().single().content as ChatMessage.Content.Text).text)
    }

    @Test
    fun `a card room and its custom message survive restart and a deleted room does not come back`() = runTest {
        val path = tempFolder.root.resolve("card.sqlite3").absolutePath
        val payload = byteArrayOf(4, 5, 6)
        val imported = room(
            footer = ChatRoomFooter.Card(ChatCustomMessage("register", payload)),
            messages = listOf(
                imported(
                    messageId = "card-1",
                    author = ChatMessageAuthor.PRODUCT,
                    originParticipantId = "product",
                    timestamp = 500uL,
                    body = ChatMessageBody.Custom(ChatCustomBody("card", byteArrayOf(1)), alt = "A card"),
                    status = ChatMessageStatus.SENT,
                    order = 1,
                )
            ),
        )
        val firstStore = openChatStore(path)
        firstStore.importProductRoom(imported)
        val firstReader = RustProductChatReader(FakeAccess(firstStore))
        val ref = checkNotNull(firstReader.ref(chatId))

        val summary = firstReader.summariesFlow(listOf(extensionId)).first().single()
        val preview = summary.lastMessage!!
        val previewCustom = preview.content as ChatMessage.Content.Custom<*>
        assertEquals(
            ProductsMessageContent("card", byteArrayOf(1).toDataByteArray(), "A card"),
            previewCustom.content.getOrThrow(),
        )
        firstStore.closeDatabase()

        val reopened = openChatStore(path)
        val reopenedReader = RustProductChatReader(FakeAccess(reopened))
        assertEquals("Lobby", reopenedReader.metadata(chatId).name)
        val stored = reopened.room(productId, roomId)!!
        val footer = stored.footer as ChatRoomFooter.Card
        assertEquals("register", footer.v1.messageType)
        assertTrue(footer.v1.payload.contentEquals(payload))
        assertEquals(ChatImportOutcome.ALREADY_IMPORTED, reopened.importProductRoom(imported))
        val message = reopenedReader.messagesFlow(chatId, checkNotNull(reopenedReader.ref(chatId))).first().single()
        val custom = message.content as ChatMessage.Content.Custom<*>
        assertEquals(ProductsMessageContent("card", byteArrayOf(1).toDataByteArray(), "A card"), custom.content.getOrThrow())
        assertEquals(extensionId, custom.rendererId)

        assertTrue(reopenedReader.deleteRoom(checkNotNull(reopenedReader.ref(chatId))))
        assertNull(reopened.room(productId, roomId))
        assertTrue(reopenedReader.summariesFlow(listOf(extensionId)).first().isEmpty())
        assertEquals(ChatImportOutcome.ALREADY_IMPORTED, reopened.importProductRoom(imported))
        assertNull(reopened.room(productId, roomId))
    }

    @Test
    fun `a failed legacy import keeps the room off the Rust reader`() = runTest {
        val store = openStore("fallback.sqlite3")
        store.importProductRoom(room(messages = emptyList()))
        val reader = RustProductChatReader(FakeAccess(store, mapOf((productId.value to roomId) to LegacyRoomOwnership.BLOCKED)))

        assertNull(reader.ref(chatId))
        val nativeRoom = ChatId.forExtensionRoom("OtherExtension", roomId)
        assertNull(reader.ref(nativeRoom))
    }

    @Test
    fun `the user edits and reacts in a Rust product room`() = runTest {
        val store = openStore("actions.sqlite3")
        store.importProductRoom(
            room(
                messages = listOf(
                    imported(
                        messageId = "user-1",
                        author = ChatMessageAuthor.USER,
                        originParticipantId = "user",
                        timestamp = 100uL,
                        body = ChatMessageBody.Text("first"),
                        status = ChatMessageStatus.SENT,
                        order = 1,
                    )
                )
            )
        )
        val reader = RustProductChatReader(FakeAccess(store))
        val ref = checkNotNull(reader.ref(chatId))

        reader.placeUserReaction(ref, "user-1", "👍")
        val reaction = reader.reactionSummariesFlow(ref).first().getValue("user-1").single()
        assertEquals("👍" to true, reaction.emoji to reaction.reactedByUser)

        val edited = reader.editUserMessage(chatId, ref, "user-1", "second")
        assertEquals("second", (edited.content as ChatMessage.Content.Text).text)
        val message = reader.messagesFlow(chatId, ref).first().single()
        assertEquals("second", (message.content as ChatMessage.Content.Text).text)
        assertEquals(listOf("first", "second"), reader.editHistory(chatId, ref, "user-1").map { it.text })

        reader.removeUserReaction(ref, "user-1", "👍")
        assertTrue(reader.reactionSummariesFlow(ref).first().isEmpty())
    }

    // A product can delete the quoted message while the user writes the reply. The send must fail in a
    // way the screen can tell apart, so it keeps the draft, and must not store the reply without its quote.
    @Test
    fun `a reply to a message the product deleted is refused and stores nothing`() = runTest {
        val store = openStore("deleted-quote.sqlite3")
        store.importProductRoom(
            room(
                messages = listOf(
                    imported(
                        messageId = "product-1",
                        author = ChatMessageAuthor.PRODUCT,
                        originParticipantId = "product",
                        timestamp = 100uL,
                        body = ChatMessageBody.Text("hi"),
                        status = ChatMessageStatus.SENT,
                        order = 1,
                    )
                )
            )
        )
        val reader = RustProductChatReader(FakeAccess(store))
        val ref = checkNotNull(reader.ref(chatId))
        val reply = ChatMessage(
            id = "user-1",
            chatId = chatId,
            timestamp = 200,
            origin = ChatMessageOrigin.User,
            content = ChatMessage.Content.Text("hello"),
            status = ChatMessage.Status.IS_DELIVERED,
            sortOrder = null,
            replyToMessageId = "product-deleted",
        )

        val refused = runCatching { reader.appendUserMessage(chatId, ref, reply) }

        assertTrue(refused.exceptionOrNull() is QuotedMessageUnavailableError)
        assertEquals(listOf("product-1"), reader.messagesFlow(chatId, ref).first().map { it.id })
    }

    @Test
    fun `a quote deleted between lookup and write also refuses the reply`() = runTest {
        val store = mockk<NativeChatStore>()
        val quoted = mockk<NativeChatMessage> {
            every { messageId } returns "product-1"
            every { storedId } returns "stored-1"
            every { order } returns 1L
        }
        coEvery { store.messages(productId, roomId, null, any()) } returns listOf(quoted)
        coEvery { store.appendUserMessage(productId, roomId, "reply", any(), "stored-1", 200uL) } throws ChatStoreException.UnknownMessage()
        val reader = RustProductChatReader(FakeAccess(store))
        val ref = checkNotNull(reader.ref(chatId))
        val reply = ChatMessage(
            id = "reply",
            chatId = chatId,
            timestamp = 200,
            origin = ChatMessageOrigin.User,
            content = ChatMessage.Content.Text("hello"),
            status = ChatMessage.Status.IS_DELIVERED,
            sortOrder = null,
            replyToMessageId = "product-1",
        )

        val refused = runCatching { reader.appendUserMessage(chatId, ref, reply) }

        assertTrue(refused.exceptionOrNull() is QuotedMessageUnavailableError)
        coVerify(exactly = 1) { store.appendUserMessage(productId, roomId, "reply", any(), "stored-1", 200uL) }
    }

    // The store answers NotConfigured or UnknownRoom only before it writes, for example when the room was
    // declared again or deleted while the write waited. The chat screen needs an error it can tell apart to
    // give the text back. A database failure can follow a commit, so it must not read as not sent.
    @Test
    fun `a message or edit the store refused before writing reads as not sent`() = runTest {
        val failures = listOf(ChatStoreException.NotConfigured(), ChatStoreException.UnknownRoom(), ChatStoreException.Database("disk I/O error"))

        val outcomes = failures.map { failure ->
            val store = mockk<NativeChatStore>()
            coEvery { store.appendUserMessage(productId, roomId, "user-1", any(), null, 200uL) } throws failure
            coEvery { store.editUserMessage(productId, roomId, "user-1", "second", any()) } throws failure
            sendAndEdit(FakeAccess(store))
        }

        assertEquals(
            listOf(
                MessageNotSentError::class to MessageNotSentError::class,
                MessageNotSentError::class to MessageNotSentError::class,
                ChatStoreException.Database::class to ChatStoreException.Database::class,
            ),
            outcomes,
        )
    }

    @Test
    fun `a message or edit without a store reads as not sent`() = runTest {
        val access = mockk<ProductChatStoreAccess> { coEvery { awaitStore() } returns null }

        assertEquals(MessageNotSentError::class to MessageNotSentError::class, sendAndEdit(access))
    }

    // No screen has the room open, so the product never received the text. It must read as refused so the screen
    // gives the text back, while a room the store keeps still goes on to the store.
    @Test
    fun `a message or edit no open screen could send is refused, and a room the store keeps is not touched`() = runTest {
        val store = mockk<NativeChatStore>()
        coEvery { store.room(productId, roomId) } returns mockk<NativeChatRoom> { every { config.productSource } returns true }
        val reader = RustProductChatReader(FakeAccess(store))
        val ref = checkNotNull(reader.ref(chatId))

        val send = runCatching { reader.sendToProductKeptRoom(ref, "hello", replyTo = null) }
        val edit = runCatching { reader.editInProductKeptRoom(ref, "user-1", "second") }
        coEvery { store.room(productId, roomId) } returns mockk<NativeChatRoom> { every { config.productSource } returns false }

        assertEquals(
            Triple(MessageRefusedError::class, MessageRefusedError::class, false),
            Triple(send.exceptionOrNull()?.let { it::class }, edit.exceptionOrNull()?.let { it::class }, reader.sendToProductKeptRoom(ref, "hello", null)),
        )
    }

    private suspend fun sendAndEdit(access: ProductChatStoreAccess): Pair<KClass<*>?, KClass<*>?> {
        val reader = RustProductChatReader(access)
        val ref = checkNotNull(reader.ref(chatId))
        val message = ChatMessage(
            id = "user-1",
            chatId = chatId,
            timestamp = 200,
            origin = ChatMessageOrigin.User,
            content = ChatMessage.Content.Text("hello"),
            status = ChatMessage.Status.IS_DELIVERED,
            sortOrder = null,
        )
        val send = runCatching { reader.appendUserMessage(chatId, ref, message) }
        val edit = runCatching { reader.editUserMessage(chatId, ref, "user-1", "second") }
        return send.exceptionOrNull()?.let { it::class } to edit.exceptionOrNull()?.let { it::class }
    }

    private fun room(
        footer: ChatRoomFooter = ChatRoomFooter.TextInput,
        messages: List<ImportedChatMessage>,
    ) = ImportedProductRoom(
        productId = productId,
        roomId = roomId,
        name = "Lobby",
        icon = null,
        footer = footer,
        createdAt = 1_000uL,
        messages = messages,
    )

    private fun imported(
        messageId: String,
        author: ChatMessageAuthor,
        originParticipantId: String,
        timestamp: ULong,
        body: ChatMessageBody,
        status: ChatMessageStatus,
        order: Long,
        unread: Boolean = false,
        replyTo: String? = null,
    ) = ImportedChatMessage(
        messageId = messageId,
        author = author,
        originParticipantId = originParticipantId,
        timestamp = timestamp,
        body = body,
        status = status,
        replyTo = replyTo,
        editedAt = null,
        revision = null,
        order = order,
        unread = unread,
        reactions = emptyList(),
    )

    private suspend fun openStore(name: String): NativeChatStore =
        openChatStore(tempFolder.root.resolve(name).absolutePath)

    private class FakeAccess(
        private val store: NativeChatStore,
        private val ownership: Map<Pair<String, String>, LegacyRoomOwnership> = emptyMap(),
    ) : ProductChatStoreAccess {
        override fun chatDatabaseFile(): File = File("/tmp/chat.sqlite3")
        override suspend fun awaitStore(): NativeChatStore = store
        override fun legacyRoomOwnership(productId: ProductId, roomId: String): LegacyRoomOwnership? =
            ownership[productId.value to roomId]
    }
}
