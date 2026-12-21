package io.paritytech.polkadotapp.feature_chats_impl.domain

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtension
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatPreview
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.productChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.domain.usecase.DeleteRoomUseCase
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageProcessingRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRoomRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactsRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.MessageRevisionRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.rustchat.RustProductChatReader
import io.paritytech.polkadotapp.feature_chats_impl.domain.chatDisplay.ChatDisplayGenerator
import io.paritytech.polkadotapp.feature_chats_impl.domain.middleware.ChatExtensionRegistry
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatSummary
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.LastMessageSummary
import io.paritytech.polkadotapp.feature_chats_impl.domain.originDisplay.DmChatMessageOriginDisplayResolver
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ProductId
import kotlin.time.Duration.Companion.seconds

/**
 * The chat list combines native contact summaries with Rust product summaries, deduplicates a
 * legacy row, and refreshes when either source changes. Ordering across the two stores uses the
 * message time, not their unrelated sequence counters.
 */
class ChatEngineMixedChatListTest {
    private val productId = ProductId.parse("dim2.dot").getOrThrow()
    private val extensionId = productChatExtensionId(productId)
    private val productChatId = ChatId.forExtensionRoom(extensionId, "lobby")
    private val dmChatId = ChatId.fromRawValue(ByteArray(32) { 1 })

    private val roomSummaries = MutableStateFlow<List<LastMessageSummary>>(emptyList())
    private val rustSummaries = MutableStateFlow<List<LastMessageSummary>>(emptyList())
    private val chatMessageRepository: ChatMessageRepository = mockk()
    private val chatExtensionRegistry: ChatExtensionRegistry = mockk()
    private val rustProductChatReader: RustProductChatReader = mockk()

    init {
        every { rustProductChatReader.isReadOnlyRoom(any()) } returns false
    }

    private val engine = ChatEngine(
        chatMessageRepository = chatMessageRepository,
        chatMessageProcessingRepository = mockk<ChatMessageProcessingRepository>(relaxed = true),
        chatExtensionRegistry = chatExtensionRegistry,
        accountRepository = mockk(relaxed = true),
        contactsRepository = mockk<ContactsRepository>(relaxed = true),
        messageRevisionRepository = mockk<MessageRevisionRepository>(relaxed = true),
        dmChatMessageOriginDisplayResolverFactory = mockk<DmChatMessageOriginDisplayResolver.Factory>(relaxed = true),
        chatDisplayGenerator = mockk<ChatDisplayGenerator>(relaxed = true),
        messageSaveProcessors = emptySet(),
        headerRenderers = emptyMap(),
        originConfigurations = emptyMap(),
        chatRoomRepository = mockk<ChatRoomRepository>(relaxed = true),
        deleteRoomUseCase = mockk<DeleteRoomUseCase>(relaxed = true),
        rustProductChatReader = rustProductChatReader,
    )

    @Test
    fun `native DMs and Rust product rooms combine, deduplicate and refresh in comparable time order`() = runBlocking {
        val extension = mockk<ChatExtension> {
            every { id } returns extensionId
            every { customMessageRenderers() } returns emptyList()
            every { customChatPreviewDelegate(any()) } returns null
        }
        every { chatExtensionRegistry.observeActiveExtensions() } returns flowOf(listOf(extension))
        every { chatExtensionRegistry.observeAllExtensions() } returns flowOf(listOf(extension))
        every { chatMessageRepository.subscribeLastMessageSummaries(any()) } returns roomSummaries
        every { rustProductChatReader.summariesFlow(any()) } returns rustSummaries

        roomSummaries.value = listOf(summary(dmChatId, timestamp = 200, sortOrder = 1, text = "dm"))
        rustSummaries.value = listOf(summary(productChatId, timestamp = 100, sortOrder = null, text = "product"))

        val scope = object : ComputationalScope, CoroutineScope by CoroutineScope(Dispatchers.Unconfined) {}
        val emissions = mutableListOf<List<ChatSummary>>()
        val job = launch {
            with(scope) { engine.subscribeChatSummaries() }.collect { emissions += it }
        }
        awaitEmissions(emissions, 1)
        assertEquals(
            listOf(dmChatId to "dm", productChatId to "product"),
            emissions.last().map { it.chatId to it.messageText() },
        )

        // A new product store revision puts the product room first.
        rustSummaries.value = listOf(summary(productChatId, timestamp = 300, sortOrder = null, text = "product new"))
        awaitEmissions(emissions, 2)
        assertEquals(listOf(productChatId, dmChatId), emissions.last().map { it.chatId })

        // A new native DM summary puts the DM first again.
        roomSummaries.value = listOf(summary(dmChatId, timestamp = 400, sortOrder = 1, text = "dm new"))
        awaitEmissions(emissions, 3)
        assertEquals(listOf(dmChatId, productChatId), emissions.last().map { it.chatId })

        // A stale legacy product summary from Room never doubles the Rust room.
        roomSummaries.value = listOf(
            summary(dmChatId, timestamp = 400, sortOrder = 1, text = "dm new"),
            summary(productChatId, timestamp = 350, sortOrder = 2, text = "legacy"),
        )
        awaitEmissions(emissions, 4)
        val listed = emissions.last()
        assertEquals(2, listed.size)
        assertEquals(1, listed.count { it.chatId == productChatId })

        job.cancel()
    }

    @Test
    fun `a skewed mixed triple keeps one order across input permutations`() = runBlocking {
        val extension = mockk<ChatExtension> {
            every { id } returns extensionId
            every { customMessageRenderers() } returns emptyList()
            every { customChatPreviewDelegate(any()) } returns null
        }
        every { chatExtensionRegistry.observeActiveExtensions() } returns flowOf(listOf(extension))
        every { chatExtensionRegistry.observeAllExtensions() } returns flowOf(listOf(extension))
        every { chatMessageRepository.subscribeLastMessageSummaries(any()) } returns roomSummaries
        every { rustProductChatReader.summariesFlow(any()) } returns rustSummaries

        val dmA = ChatId.fromRawValue(ByteArray(32) { 1 })
        val dmB = ChatId.fromRawValue(ByteArray(32) { 2 })
        val a = summary(dmA, timestamp = 100, sortOrder = 10, text = "a")
        val b = summary(dmB, timestamp = 300, sortOrder = 5, text = "b")
        val c = summary(productChatId, timestamp = 200, sortOrder = null, text = "c")
        val expected = listOf(productChatId, dmA, dmB)

        val scope = object : ComputationalScope, CoroutineScope by CoroutineScope(Dispatchers.Unconfined) {}
        for (permutation in listOf(
            listOf(a, b, c),
            listOf(c, b, a),
            listOf(b, c, a),
        )) {
            roomSummaries.value = permutation.filter { it.chatId != productChatId }
            rustSummaries.value = permutation.filter { it.chatId == productChatId }
            val listed = with(scope) { engine.subscribeChatSummaries() }
                .let { flow -> withTimeout(5.seconds) { flow.first { it.size == 3 } } }
            assertEquals(expected, listed.map { it.chatId })
        }
    }

    private suspend fun awaitEmissions(emissions: List<List<ChatSummary>>, count: Int) {
        withTimeout(5.seconds) {
            while (emissions.size < count) delay(10)
        }
    }

    private fun summary(chatId: ChatId, timestamp: Long, sortOrder: Long?, text: String) = LastMessageSummary(
        chatId = chatId,
        lastMessage = ChatMessage(
            id = "message-$chatId-$timestamp",
            chatId = chatId,
            timestamp = timestamp,
            origin = ChatMessageOrigin.User,
            content = ChatMessage.Content.Text(text),
            status = ChatMessage.Status.IS_SENT,
            sortOrder = null,
        ),
        lastMessageSortOrder = sortOrder,
        unseenCount = 0,
        hasUnseenReaction = false,
        chatCreatedAt = timestamp,
        roomMetadata = RoomMetadata(name = null, icon = null),
        fromProductStore = chatId == productChatId,
    )

    private fun ChatSummary.messageText(): String {
        val preview = preview as ChatPreview.Message
        return (preview.message.content as ChatMessage.Content.Text).text
    }
}
