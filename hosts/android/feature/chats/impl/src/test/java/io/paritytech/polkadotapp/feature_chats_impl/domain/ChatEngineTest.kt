package io.paritytech.polkadotapp.feature_chats_impl.domain

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.slot
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.domain.model.requireX25519PublicKey
import io.paritytech.polkadotapp.feature_account_api.domain.model.SharedSecretDerivationDomain
import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtension
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtensionContext
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtensionInputSlot
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.DefaultRoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.NewMessagesRoomFilter
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Contact
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductRoomRef
import io.paritytech.polkadotapp.feature_chats_api.domain.model.productChatExtensionId
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactsRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.rustchat.RustProductChatReader
import io.paritytech.polkadotapp.feature_chats_impl.domain.chatDisplay.ChatDisplayGenerator
import io.paritytech.polkadotapp.feature_chats_impl.domain.middleware.ChatExtensionRegistry
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatAvatar
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatDisplay
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.ChatMessageAuthor
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.NativeChatMessage
import uniffi.truapi.NativeChatRoom
import uniffi.truapi.NativeChatSendRoute
import uniffi.truapi.NativeChatSentMessage
import uniffi.truapi.NativeChatStore
import uniffi.truapi.ProductId
import kotlin.time.Instant

class ChatEngineTest {
    private val contactsRepository: ContactsRepository = mockk()
    private val chatDisplayGenerator: ChatDisplayGenerator = mockk()
    private val chatExtensionRegistry: ChatExtensionRegistry = mockk()
    private val rustProductChatReader: RustProductChatReader = mockk()

    private val chatEngine = engine(rustProductChatReader)

    private fun engine(reader: RustProductChatReader) = ChatEngine(
        chatMessageRepository = mockk(),
        chatMessageProcessingRepository = mockk(),
        chatExtensionRegistry = chatExtensionRegistry,
        accountRepository = mockk(),
        contactsRepository = contactsRepository,
        messageRevisionRepository = mockk(),
        dmChatMessageOriginDisplayResolverFactory = mockk(),
        chatDisplayGenerator = chatDisplayGenerator,
        messageSaveProcessors = emptySet(),
        headerRenderers = emptyMap(),
        originConfigurations = emptyMap(),
        chatRoomRepository = mockk(),
        deleteRoomUseCase = mockk(),
        rustProductChatReader = reader,
    )

    init {
        every { rustProductChatReader.isReadOnlyRoom(any()) } returns false
    }

    private val contactAccountId = ByteArray(32) { 1 }.intoAccountId()
    private val contact = Contact(
        accountId = contactAccountId,
        username = "alice",
        chatKey = ByteArray(32) { 2 }.requireX25519PublicKey(),
        ourMetaAccountId = 1,
        avatarUrl = null,
        sharedSecretDerivationDomain = SharedSecretDerivationDomain.CHAT,
        addedAt = Instant.fromEpochMilliseconds(0),
    )
    private val contactDisplay = ChatDisplay("alice", ChatAvatar.Account("alice", themeSeed = contactAccountId.value))

    @Test
    fun `contact removed while the chat is observed emits a failure instead of throwing`() = runTest {
        every { contactsRepository.subscribeContact(contactAccountId) } returns flowOf(contact, null)
        every { chatDisplayGenerator.generateAccountChatDisplay(contactAccountId, "alice", null) } returns contactDisplay

        val emissions = chatEngine.observeChatDisplay(ChatId.fromContact(contactAccountId)).toList()

        assertEquals(2, emissions.size)
        assertSame(contactDisplay, emissions[0].getOrNull())
        assertTrue(emissions[1].exceptionOrNull() is IllegalStateException)
    }

    // A product's icon loads on demand, so its chat shows the product's letter until the icon arrives.
    @Test
    fun `an extension icon is drawn over the extension's letter avatar`() = runTest {
        val chatId = ChatId.forExtensionRoom("dim2.paseo", "jollity")
        val extension = mockk<ChatExtension> {
            every { defaultRoomMetadata } returns DefaultRoomMetadata("Jollity", icon = "product-icon:dim2.paseo")
        }
        coEvery { chatExtensionRegistry.getExtensionForChat(chatId) } returns extension

        val avatar = chatEngine.getDefaultChatExtensionDisplay(chatId).getOrNull()?.avatar as? ChatAvatar.Url

        assertEquals("product-icon:dim2.paseo" to "Jollity", avatar?.url to avatar?.placeholder?.name)
    }

    @Test
    fun `a product deletion closes the feed even if the extension is still bound`() = runTest {
        val product = ProductId.parse("example.dot").getOrThrow()
        val extensionId = productChatExtensionId(product)
        val chatId = ChatId.forExtensionRoom(extensionId, "room")
        val room = ProductRoomRef(product, "room", extensionId)
        val extension = mockk<ChatExtension>()
        coEvery { chatExtensionRegistry.getExtension(extensionId) } returns extension
        every { extension.observeInputSlot(chatId) } returns flowOf(ChatExtensionInputSlot.TextInput)
        coEvery { rustProductChatReader.ref(chatId) } returns room
        every { rustProductChatReader.roomExistsFlow(room) } returns flowOf(true, false)
        val inputs = chatEngine.subscribeUserInputStateChat(chatId).toList()
        assertTrue(inputs.first() is ChatUserInputState.SendMessage)
        assertEquals(ChatUserInputState.ChatRemoved, inputs.last())
    }

    @Test
    fun `a product room placeholder comes from the Rust store`() = runTest {
        val productId = ProductId.parse("dim2.dot").getOrThrow()
        val extensionId = productChatExtensionId(productId)
        val chatId = ChatId.forExtensionRoom(extensionId, "lobby")
        val roomRef = ProductRoomRef(productId, "lobby", extensionId)
        coEvery { rustProductChatReader.ref(chatId) } returns roomRef
        every { rustProductChatReader.placeholderFlow(roomRef) } returns flowOf("Say hello")

        assertEquals(listOf("Say hello"), chatEngine.observeRoomPlaceholder(chatId).toList())
    }

    @Test
    fun `leaving the feed during append still posts once to the active product`() = runTest {
        val posts = cancelDuringAppend(NativeChatSendRoute.MESSAGE_POSTED)
        assertEquals(listOf("first" to ChatMessage.Status.IS_SENT), posts.map { it.id to it.status })
    }

    @Test
    fun `leaving the feed during a user action never posts a second copy to the product`() = runTest {
        assertEquals(emptyList<ChatMessage>(), cancelDuringAppend(NativeChatSendRoute.USER_ACTION))
    }

    private suspend fun TestScope.cancelDuringAppend(route: NativeChatSendRoute): List<ChatMessage> {
        val room = StoredRoom(route)
        val posts = mutableListOf<ChatMessage>()
        val messages = subscribe(room)
        val subscriber = backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { messages.toList(posts) }
        val changes = mutableListOf<Unit>()
        val observer = backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) {
            room.engine.observeMessagesChanged().toList(changes)
        }
        val send = launch { room.send("first") { error("the feed has closed") } }
        room.appending.await()

        send.cancel()
        room.committed.complete(Unit)
        send.join()
        testScheduler.runCurrent()

        assertTrue(send.isCancelled)
        assertEquals(listOf(Unit), changes)
        observer.cancelAndJoin()
        subscriber.cancelAndJoin()
        return posts
    }

    @Test
    fun `a replacement subscription cannot receive a previous session's committed post`() = runTest {
        val room = StoredRoom()
        val messages = subscribe(room)
        val previous = backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { messages.collect {} }
        val send = launch { room.send("previous") }
        room.appending.await()
        previous.cancelAndJoin()

        val posts = mutableListOf<ChatMessage>()
        val replacement = backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { messages.toList(posts) }
        room.committed.complete(Unit)
        send.join()
        room.send("current")
        testScheduler.runCurrent()

        assertEquals(listOf("current"), posts.map { it.id })
        replacement.cancelAndJoin()
    }

    @Test
    fun `a full subscriber buffer neither blocks the feed nor discards committed posts`() = runTest {
        val room = StoredRoom()
        val posts = mutableListOf<ChatMessage>()
        val messages = subscribe(room)
        val resume = CompletableDeferred<Unit>()
        val subscriber = backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) {
            messages.collect {
                resume.await()
                posts += it
            }
        }
        room.committed.complete(Unit)

        val ids = List(67) { it.toString() }
        val sender = launch { for (id in ids) room.send(id) }
        testScheduler.runCurrent()
        val finishedWhileBlocked = sender.isCompleted
        resume.complete(Unit)
        testScheduler.runCurrent()

        assertTrue(finishedWhileBlocked)
        assertEquals(ids, posts.map { it.id })
        subscriber.cancelAndJoin()
    }

    private fun TestScope.subscribe(room: StoredRoom): Flow<ChatMessage> {
        val context = slot<ChatExtensionContext>()
        val extension = mockk<ChatExtension> {
            every { id } returns room.extensionId
            every { customMessageRenderers() } returns emptyList()
            every { with(capture(context)) { startGlobalWork() } } returns Unit
        }
        coEvery { chatExtensionRegistry.getAllExtensions() } returns listOf(extension)
        every { chatExtensionRegistry.getStaticExtensions() } returns listOf(extension)
        every { chatExtensionRegistry.observeExternalExtensions() } returns flowOf(emptyList())
        with(ComputationalScope(backgroundScope)) { room.engine.startExtensions() }
        testScheduler.runCurrent()
        return context.captured.subscribeNewMessages(NewMessagesRoomFilter.AnyFromExtension(room.extensionId))
    }

    private inner class StoredRoom(route: NativeChatSendRoute = NativeChatSendRoute.MESSAGE_POSTED) {
        private val product = ProductId.parse("example.dot").getOrThrow()
        val extensionId = productChatExtensionId(product)
        private val chatId = ChatId.forExtensionRoom(extensionId, "room")
        val appending = CompletableDeferred<Unit>()
        val committed = CompletableDeferred<Unit>()
        private val store = mockk<NativeChatStore>()
        private val access = mockk<ProductChatStoreAccess> {
            coEvery { awaitStore() } returns store
            every { legacyRoomOwnership(product, "room") } returns null
        }
        val engine = engine(RustProductChatReader(access))

        init {
            coEvery { store.room(product, "room") } returns mockk<NativeChatRoom> { every { config.productSource } returns false }
            coEvery { store.appendUserMessage(product, "room", any(), any(), null, any()) } coAnswers {
                val id = arg<String>(2)
                val content = arg<ChatMessageBody>(3)
                appending.complete(Unit)
                committed.await()
                val savedStatus = if (route == NativeChatSendRoute.MESSAGE_POSTED) ChatMessageStatus.SENT else ChatMessageStatus.PREPARING
                val message = mockk<NativeChatMessage> {
                    every { messageId } returns id
                    every { author } returns ChatMessageAuthor.USER
                    every { body } returns content
                    every { timestamp } returns 1uL
                    every { status } returns savedStatus
                    every { request } returns false
                    every { replyToMessageId } returns null
                }
                NativeChatSentMessage(message, route)
            }
        }

        suspend fun send(id: String, onSaved: suspend () -> Unit = {}) =
            engine.sendUserMessage(id, chatId, ChatMessage.Content.Text(id), onSaved = onSaved)
    }
}
