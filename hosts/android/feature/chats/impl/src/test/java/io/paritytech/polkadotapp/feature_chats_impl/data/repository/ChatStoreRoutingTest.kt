package io.paritytech.polkadotapp.feature_chats_impl.data.repository

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.database.dao.ChatMessageCompactionDao
import io.paritytech.polkadotapp.database.dao.ChatMessageDao
import io.paritytech.polkadotapp.database.dao.ChatMessageReactionDao
import io.paritytech.polkadotapp.database.dao.ChatRoomDao
import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageReaction
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageReactionContent
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductRoomRef
import io.paritytech.polkadotapp.feature_chats_api.domain.model.productChatExtensionId
import io.paritytech.polkadotapp.feature_chats_impl.data.rustchat.RustProductChatReader
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatMessagePlacement
import io.paritytech.polkadotapp.test_shared.testDispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.produceIn
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.truapi.ChatMessageAuthor
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ChatStoreException
import uniffi.truapi.ImportedChatMessage
import uniffi.truapi.ImportedProductRoom
import uniffi.truapi.LegacyRoomOwnership
import uniffi.truapi.NativeChatRevisionObserver
import uniffi.truapi.NativeChatRoom
import uniffi.truapi.NativeChatStore
import uniffi.truapi.NativeSubscription
import uniffi.truapi.ProductId
import uniffi.truapi.openChatStore
import java.io.File

/**
 * Mixed chat-list routing: native contact summaries keep coming from Room, product rooms the
 * Rust store owns are removed from the native summary flow, and each conversation reads its
 * history only from its owner. A failed product store leaves native DMs available.
 */
class ChatStoreRoutingTest {
    @get:Rule
    val tempFolder = TemporaryFolder()

    private val productId = ProductId.parse("dim2.dot").getOrThrow()
    private val extensionId = productChatExtensionId(productId)
    private val productRoomId = "lobby"
    private val productChatId = ChatId.forExtensionRoom(extensionId, productRoomId)
    private val dmChatId = ChatId.fromRawValue(ByteArray(32) { 3 })
    private val decoder = mockk<CustomContentDecoder>(relaxed = true)

    @Test
    fun `failed revision and read leave DMs live and recover the same room without a write`() = runTest {
        val store = mockk<NativeChatStore>()
        var subscriptions = 0
        lateinit var observer: NativeChatRevisionObserver
        every { store.observeRevisions(any()) } answers {
            observer = firstArg()
            subscriptions++
            if (subscriptions == 1) observer.onError(ChatStoreException.Database("busy")) else observer.onRevision(1u)
            mockk<NativeSubscription>(relaxed = true)
        }
        val room = mockk<NativeChatRoom> { every { roomId } returns productRoomId }
        coEvery { store.listRooms(productId) } throws ChatStoreException.Database("busy") andThen listOf(room) andThen emptyList()
        val reader = RustProductChatReader(FakeAccess(store, emptyMap()))
        val native = MutableStateFlow(1)
        val result = combine(native, reader.roomIdsFlow(extensionId, productId)) { count, rooms -> count to rooms }
            .produceIn(backgroundScope)
        assertEquals(1 to emptyList<ChatId>(), result.receive())
        native.value = 2
        assertEquals(2 to emptyList<ChatId>(), result.receive())
        assertEquals(2 to listOf(productChatId), result.receive())
        observer.onError(ChatStoreException.Database("busy"))
        native.value = 3
        assertEquals(3 to listOf(productChatId), result.receive())
        assertEquals(3 to emptyList<ChatId>(), result.receive())
        observer.onError(ChatStoreException.Database("busy"))
        yield()
        result.cancel()
        assertEquals(4, subscriptions)
    }

    @Test
    fun `the list and feed share live commits but can close independently`() = runBlocking<Unit> {
        val store = openStore("observed.sqlite3")
        try {
            val reader = RustProductChatReader(FakeAccess(store, emptyMap()))
            withTimeout(10_000) {
                val rooms = reader.summariesFlow(listOf(extensionId)).produceIn(this)
                assertTrue(rooms.receive().isEmpty())
                store.placeRoom(productId, productRoomId, "Lobby")
                assertEquals(productChatId, rooms.receive().single().chatId)
                val ref = ProductRoomRef(productId, productRoomId, extensionId)
                val feed = reader.messagesFlow(productChatId, ref).produceIn(this)
                assertTrue(feed.receive().isEmpty())
                store.appendUserMessage(productId, productRoomId, "one", ChatMessageBody.Text("hi"), null, null)
                assertEquals("one", feed.receive().single().id)
                assertEquals("one", rooms.receive().single().lastMessage?.id)
                feed.cancel()
                store.deleteRoom(productId, productRoomId)
                assertTrue(rooms.receive().isEmpty())
                rooms.cancel()
            }
        } finally {
            store.closeDatabase()
            store.close()
        }
    }

    @Test
    fun `native DMs stay in the list while the product store is unavailable`() = runTest {
        val summaries = MutableStateFlow(
            listOf(
                summary(dmChatId, name = "Alice"),
                summary(productChatId, name = "Lobby"),
            )
        )
        val chatRoomDao = mockk<ChatRoomDao> {
            every { subscribeChatSummaries() } returns summaries
            coEvery { getRoom(dmChatId.value.value) } returns io.paritytech.polkadotapp.database.model.ChatRoomLocal(
                id = dmChatId.value.value, createdAt = 1, name = "Alice", icon = null,
            )
        }
        val reader = RustProductChatReader(UnavailableAccess(tempFolder.root))
        val repository = RealChatRoomRepository(chatRoomDao, reader)

        val listed = repository.subscribeChatSummaries().first()

        assertEquals(listOf(dmChatId), listed.map { ChatId.fromRawValue(it.chatId) })
        assertEquals("Alice", repository.getRoomMetadata(dmChatId).name)
        assertEquals(null, repository.getRoomMetadata(productChatId).name)
        assertTrue(repository.getRoomMetadata(productChatId).icon == null)
    }

    @Test
    fun `a Rust-owned product room replaces its legacy native row and lists its extension rooms from the store`() = runTest {
        val store = openStore("rooms.sqlite3")
        store.importProductRoom(
            ImportedProductRoom(
                productId = productId,
                roomId = productRoomId,
                name = "Lobby",
                icon = null,
                footer = ChatRoomFooter.TextInput,
                createdAt = 1uL,
                messages = emptyList(),
            )
        )
        val access = FakeAccess(store, mapOf((productId.value to productRoomId) to LegacyRoomOwnership.IMPORTED))
        val reader = RustProductChatReader(access)
        val summaries = MutableStateFlow(
            listOf(
                summary(dmChatId, name = "Alice"),
                summary(productChatId, name = "Lobby"),
            )
        )
        val legacyRoom = io.paritytech.polkadotapp.database.model.ChatRoomLocal(
            id = productChatId.value.value, createdAt = 1, name = "Lobby", icon = null,
        )
        val chatRoomDao = mockk<ChatRoomDao> {
            every { subscribeChatSummaries() } returns summaries
            every { subscribeRoomsByPrefix(any()) } returns flowOf(listOf(legacyRoom))
            coEvery { getRoomsByPrefix(any()) } returns listOf(legacyRoom)
        }
        val repository = RealChatRoomRepository(chatRoomDao, reader)

        val listed = repository.subscribeChatSummaries().first()
        assertEquals(listOf(dmChatId), listed.map { ChatId.fromRawValue(it.chatId) })
        assertEquals("Lobby", repository.getRoomMetadata(productChatId).name)
        assertEquals(listOf(productChatId), repository.getRoomsByExtension(extensionId))
        assertEquals(listOf(productChatId), repository.subscribeRoomsByExtension(extensionId).first())
    }

    @Test
    fun `a conversation reads its history only from its owner`() = runTest {
        val store = openStore("routing.sqlite3")
        store.importProductRoom(
            ImportedProductRoom(
                productId = productId,
                roomId = productRoomId,
                name = "Lobby",
                icon = null,
                footer = ChatRoomFooter.TextInput,
                createdAt = 1uL,
                messages = listOf(
                    ImportedChatMessage(
                        messageId = "product-1",
                        author = ChatMessageAuthor.PRODUCT,
                        originParticipantId = "product",
                        timestamp = 100uL,
                        body = ChatMessageBody.Text("hi"),
                        status = ChatMessageStatus.SENT,
                        replyTo = null,
                        editedAt = null,
                        revision = null,
                        order = 1,
                        unread = false,
                        reactions = emptyList(),
                    )
                ),
            )
        )
        val reader = RustProductChatReader(FakeAccess(store, mapOf((productId.value to productRoomId) to LegacyRoomOwnership.IMPORTED)))
        val chatMessageDao = mockk<ChatMessageDao> {
            every { subscribeMessages(dmChatId.value.value) } returns flowOf(emptyList())
            coEvery { markMessagesAsReadUpToTimestamp(any(), any()) } returns Unit
        }
        val repository = RealChatMessageRepository(
            chatMessageDao = chatMessageDao,
            chatMessageCompactionDao = mockk<ChatMessageCompactionDao>(relaxed = true),
            chatMessageReactionDao = mockk<ChatMessageReactionDao>(relaxed = true),
            chatRoomRepository = mockk(relaxed = true),
            coroutineDispatchers = mockk(relaxed = true),
            rustProductChatReader = reader,
        )

        val productMessages = repository.subscribeMessages(productChatId, decoder).first()
        assertEquals(listOf("product-1"), productMessages.map { it.id })
        verify(exactly = 0) { chatMessageDao.subscribeMessages(productChatId.value.value) }

        val dmMessages = repository.subscribeMessages(dmChatId, decoder).first()
        assertTrue(dmMessages.isEmpty())
        verify(exactly = 1) { chatMessageDao.subscribeMessages(dmChatId.value.value) }

        // A product-room write cannot reach the native message tables.
        val write = runCatching {
            repository.saveMessage(
                ChatMessage(
                    id = "user-1",
                    chatId = productChatId,
                    timestamp = 1,
                    origin = ChatMessageOrigin.User,
                    content = ChatMessage.Content.Text("hello"),
                    status = ChatMessage.Status.IS_SENT,
                    sortOrder = null,
                ),
                decoder,
                placement = ChatMessagePlacement.Latest,
            )
        }
        assertTrue(write.isFailure)
        coVerify(exactly = 0) { chatMessageDao.saveMessage(any(), any(), any()) }

        // Marking seen routes to the store for product rooms and to Room for DMs.
        repository.markMessagesAsReadUpToTimestamp(productChatId, 1_000L)
        coVerify(exactly = 0) { chatMessageDao.markMessagesAsReadUpToTimestamp(productChatId.value.value, any()) }
        repository.markMessagesAsReadUpToTimestamp(dmChatId, 1_000L)
        coVerify(exactly = 1) { chatMessageDao.markMessagesAsReadUpToTimestamp(dmChatId.value.value, 1_000L) }
    }

    @Test
    fun `a failed legacy product room stays native and visible beside DMs`() = runTest {
        val store = openStore("failed.sqlite3")
        val reader = RustProductChatReader(
            FakeAccess(store, mapOf((productId.value to productRoomId) to LegacyRoomOwnership.BLOCKED)),
        )
        val summaries = MutableStateFlow(
            listOf(
                summary(dmChatId, name = "Alice"),
                summary(productChatId, name = "Legacy Lobby"),
            )
        )
        val legacyRoom = io.paritytech.polkadotapp.database.model.ChatRoomLocal(
            id = productChatId.value.value, createdAt = 1, name = "Legacy Lobby", icon = null,
        )
        val chatRoomDao = mockk<ChatRoomDao> {
            every { subscribeChatSummaries() } returns summaries
            coEvery { getRoom(productChatId.value.value) } returns legacyRoom
        }
        val repository = RealChatRoomRepository(chatRoomDao, reader)

        val listed = repository.subscribeChatSummaries().first()
        assertEquals(listOf(dmChatId, productChatId), listed.map { ChatId.fromRawValue(it.chatId) })
        assertEquals("Legacy Lobby", repository.getRoomMetadata(productChatId).name)
        assertTrue(reader.ref(productChatId) == null)
    }

    @Test
    fun `a deleted imported room stays hidden even while its legacy row remains`() = runTest {
        val store = openStore("deleted.sqlite3")
        store.importProductRoom(
            ImportedProductRoom(
                productId = productId,
                roomId = productRoomId,
                name = "Lobby",
                icon = null,
                footer = ChatRoomFooter.TextInput,
                createdAt = 1uL,
                messages = emptyList(),
            )
        )
        val reader = RustProductChatReader(FakeAccess(store, mapOf((productId.value to productRoomId) to LegacyRoomOwnership.IMPORTED)))
        assertTrue(reader.deleteRoom(
            ProductRoomRef(productId, productRoomId, extensionId),
        ))
        val summaries = MutableStateFlow(
            listOf(
                summary(dmChatId, name = "Alice"),
                summary(productChatId, name = "Lobby"),
            )
        )
        val chatRoomDao = mockk<ChatRoomDao> {
            every { subscribeChatSummaries() } returns summaries
        }
        val repository = RealChatRoomRepository(chatRoomDao, reader)

        val listed = repository.subscribeChatSummaries().first()
        assertEquals(listOf(dmChatId), listed.map { ChatId.fromRawValue(it.chatId) })
    }

    @Test
    fun `a blocked legacy room stays visible read-only and refuses writes without touching native data`() = runTest {
        val store = mockk<NativeChatStore>()
        val access = FakeAccess(store, mapOf((productId.value to productRoomId) to LegacyRoomOwnership.BLOCKED))
        val reader = RustProductChatReader(access)
        val chatMessageDao = mockk<ChatMessageDao>(relaxed = true)
        val chatRoomDao = mockk<ChatRoomDao> {
            every { subscribeChatSummaries() } returns MutableStateFlow(
                listOf(
                    summary(dmChatId, name = "Alice"),
                    summary(productChatId, name = "Legacy"),
                )
            )
            coEvery { getRoom(productChatId.value.value) } returns io.paritytech.polkadotapp.database.model.ChatRoomLocal(
                id = productChatId.value.value, createdAt = 1, name = "Legacy", icon = null,
            )
            coEvery { getRoom(dmChatId.value.value) } returns io.paritytech.polkadotapp.database.model.ChatRoomLocal(
                id = dmChatId.value.value, createdAt = 1, name = "Alice", icon = null,
            )
        }
        val roomRepository = RealChatRoomRepository(chatRoomDao, reader)
        val messageRepository = RealChatMessageRepository(
            chatMessageDao = chatMessageDao,
            chatMessageCompactionDao = mockk(relaxed = true),
            chatMessageReactionDao = mockk(relaxed = true),
            chatRoomRepository = roomRepository,
            coroutineDispatchers = testDispatchers(),
            rustProductChatReader = reader,
        )

        assertTrue(reader.isReadOnlyRoom(productChatId))
        assertEquals(null, reader.ref(productChatId))
        assertEquals(listOf(dmChatId, productChatId), roomRepository.subscribeChatSummaries().first().map { ChatId.fromRawValue(it.chatId) })
        assertEquals("Legacy", roomRepository.getRoomMetadata(productChatId).name)
        assertTrue(runCatching { roomRepository.deleteRoom(productChatId) }.isFailure)
        assertTrue(runCatching {
            messageRepository.saveMessage(
                ChatMessage.new(
                    chatId = productChatId,
                    content = ChatMessage.Content.Text("nope"),
                    origin = ChatMessageOrigin.User,
                ),
                AlwaysFailCustomContentDecoder(),
                placement = ChatMessagePlacement.Latest,
            )
        }.isFailure)
        messageRepository.markMessagesAsReadUpToTimestamp(productChatId, 10L)
        messageRepository.addReaction(
            ChatMessageReaction("m1", ChatMessageReactionContent("👍"), ChatMessageOrigin.User, 1L),
            productChatId,
        )
        coVerify(exactly = 0) { chatMessageDao.markMessagesAsReadUpToTimestamp(any(), any()) }
        coVerify(exactly = 0) { chatMessageDao.saveMessage(any(), any(), any()) }
        assertEquals("Alice", roomRepository.getRoomMetadata(dmChatId).name)
    }

    private fun summary(chatId: ChatId, name: String) = ChatRoomDao.ChatRoomSummaryLocal(
        chatId = chatId.value.value,
        createdAt = 1,
        roomName = name,
        roomIcon = null,
        unseenCount = 0,
        hasUnseenReaction = false,
        lastMessage = null,
    )

    private suspend fun openStore(name: String): NativeChatStore =
        openChatStore(tempFolder.root.resolve(name).absolutePath)

    private class UnavailableAccess(private val directory: File) : ProductChatStoreAccess {
        override fun chatDatabaseFile(): File = File(directory, "chat.sqlite3")
        override suspend fun awaitStore(): NativeChatStore? = null
        override fun legacyRoomOwnership(productId: ProductId, roomId: String): LegacyRoomOwnership? = null
    }

    private class FakeAccess(
        private val store: NativeChatStore,
        private val ownership: Map<Pair<String, String>, LegacyRoomOwnership>,
    ) : ProductChatStoreAccess {
        override fun chatDatabaseFile(): File = File("/tmp/chat.sqlite3")
        override suspend fun awaitStore(): NativeChatStore = store
        override fun legacyRoomOwnership(productId: ProductId, roomId: String): LegacyRoomOwnership? =
            ownership[productId.value to roomId]
    }
}
