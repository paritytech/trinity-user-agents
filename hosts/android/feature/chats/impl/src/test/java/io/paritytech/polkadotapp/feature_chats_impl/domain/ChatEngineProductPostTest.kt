package io.paritytech.polkadotapp.feature_chats_impl.domain

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtension
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtensionContext
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.NewMessagesRoomFilter
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.UnknownChatRoomException
import io.paritytech.polkadotapp.feature_chats_impl.data.declarations.ChatRoomDeclarationsWriter
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRoomRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactsRepository
import io.paritytech.polkadotapp.feature_chats_impl.domain.middleware.ChatExtensionRegistry
import io.paritytech.polkadotapp.feature_chats_impl.domain.productRoom.ProductRoomDeclarer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * A product posts into a room that a delete can remove at any time. The room check and the insert share one
 * transaction, and the rest of the app hears of the message only after that transaction stored it.
 */
class ChatEngineProductPostTest {
    private val extensionId = "ProductBot_game.dot"
    private val room = ChatId.forExtensionRoom(extensionId, "lobby")

    private val chatRoomRepository: ChatRoomRepository = mockk()
    private val chatMessageRepository: ChatMessageRepository = mockk()
    private val contactsRepository: ContactsRepository = mockk()
    private val declarationsWriter: ChatRoomDeclarationsWriter = mockk()
    private val chatExtensionRegistry: ChatExtensionRegistry = mockk()
    private val extension = CapturingExtension(extensionId)

    private var roomExists = true
    private var inTransaction = false
    private val events = mutableListOf<String>()

    private val chatEngine = ChatEngine(
        chatMessageRepository = chatMessageRepository,
        chatMessageProcessingRepository = mockk(),
        chatExtensionRegistry = chatExtensionRegistry,
        accountRepository = mockk(),
        contactsRepository = contactsRepository,
        messageRevisionRepository = mockk(),
        dmChatMessageOriginDisplayResolverFactory = mockk(),
        chatDisplayGenerator = mockk(),
        messageSaveProcessors = emptySet(),
        headerRenderers = emptyMap(),
        originConfigurations = emptyMap(),
        chatRoomRepository = chatRoomRepository,
        deleteRoomUseCase = mockk(),
        productRoomDeclarer = ProductRoomDeclarer(chatRoomRepository, chatMessageRepository, mockk(), declarationsWriter, mockk()),
        productFeedApplier = mockk(),
    )

    init {
        every { chatExtensionRegistry.getStaticExtensions() } returns listOf(extension)
        every { chatExtensionRegistry.observeExternalExtensions() } returns emptyFlow()
        coEvery { chatExtensionRegistry.getAllExtensions() } returns listOf(extension)
        coEvery { chatExtensionRegistry.getExtensionForChat(any()) } returns extension
        coEvery { declarationsWriter.withTransaction<Boolean>(any()) } coAnswers {
            inTransaction = true
            try {
                firstArg<suspend () -> Boolean>().invoke()
            } finally {
                inTransaction = false
                events += "commit"
            }
        }
        coEvery { contactsRepository.withTransaction<Unit>(any()) } coAnswers { firstArg<suspend () -> Unit>().invoke() }
        coEvery { chatRoomRepository.roomExists(room) } coAnswers {
            events += "roomExists in transaction=$inTransaction"
            roomExists
        }
        coEvery { chatMessageRepository.saveMessage(any(), any(), any(), any(), any()) } coAnswers {
            events += "save in transaction=$inTransaction"
            true
        }
    }

    private fun TestScope.startedContext(): ChatExtensionContext {
        val scope = object : ComputationalScope, CoroutineScope by backgroundScope {}
        with(scope) { chatEngine.startExtensions() }
        testScheduler.runCurrent()
        return extension.context
    }

    private fun TestScope.announcements(context: ChatExtensionContext): List<ChatMessage> {
        val announced = mutableListOf<ChatMessage>()
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) {
            context.subscribeNewMessages(NewMessagesRoomFilter.AnyFromExtension(extensionId)).toList(announced)
        }
        return announced
    }

    @Test
    fun `a product message is stored in the transaction that finds its room and announced after it`() = runTest {
        val context = startedContext()
        val announced = announcements(context)

        val posted = context.postProductRoomMessage(room, ChatMessage.Content.Text("hello")).getOrThrow()

        assertEquals(
            listOf("roomExists in transaction=true", "save in transaction=true", "commit", "announced ${posted.id}"),
            events + announced.map { "announced ${it.id}" },
        )
    }

    @Test
    fun `a product message for a room that a delete removed is refused, stored nowhere and announced nowhere`() = runTest {
        roomExists = false
        val context = startedContext()
        val announced = announcements(context)

        val posted = context.postProductRoomMessage(room, ChatMessage.Content.Text("late"))

        assertEquals(true to emptyList<ChatMessage>(), (posted.exceptionOrNull() is UnknownChatRoomException) to announced)
        coVerify(exactly = 0) { chatMessageRepository.saveMessage(any(), any(), any(), any(), any()) }
    }

    private class CapturingExtension(override val id: String) : ChatExtension {
        override val activationStateExternallyControlled = false

        lateinit var context: ChatExtensionContext

        context(chatExtensionContext: ChatExtensionContext)
        override fun startGlobalWork() {
            context = chatExtensionContext
        }
    }
}
