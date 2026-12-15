package io.paritytech.polkadotapp.feature_chats_impl.domain.productRoom

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.coVerifyOrder
import io.mockk.mockk
import io.mockk.slot
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageReaction
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductFeedListeners
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductFeedUpdateModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductMessageIds
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductMessageStatusModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomMessage
import io.paritytech.polkadotapp.feature_chats_impl.data.declarations.ChatRoomDeclarationsWriter
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRoomRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.CustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.MessageRevisionRepository
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.truapi.ChatFeedChange
import uniffi.truapi.PreparedChatFeedUpdate
import uniffi.truapi.ChatFeedOutcome
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatStoredMessageIds
import uniffi.truapi.HostChatUpdateFeedError

// The adapter reads the facts and writes the decision of the core's chat room rules. Each test names the shared
// acceptance case it covers.
class ProductFeedApplierTest {
    private val extensionId = "ProductBot_game.dot"
    private val room = ChatId.forExtensionRoom(extensionId, "lobby")
    private val otherRoom = ChatId.forExtensionRoom(extensionId, "hall")
    private val chatKey = ProductMessageIds.chatKey(room)
    private val decoder: CustomContentDecoder = mockk()

    private val chatMessageRepository: ChatMessageRepository = mockk(relaxed = true)
    private val messageRevisionRepository: MessageRevisionRepository = mockk(relaxed = true)
    private val chatRoomRepository: ChatRoomRepository = mockk()
    private val feedListeners: ProductFeedListeners = mockk()

    // Records whether a call runs inside the transaction, which is what makes a failure leave the room as it was.
    private var inTransaction = false
    private val writesOutsideTransaction = mutableListOf<String>()
    private val declarationsWriter = object : ChatRoomDeclarationsWriter by mockk(relaxed = true) {
        override suspend fun <R> withTransaction(action: suspend () -> R): R {
            inTransaction = true
            try {
                return action()
            } finally {
                inTransaction = false
            }
        }
    }

    private val applier = ProductFeedApplier(chatMessageRepository, messageRevisionRepository, chatRoomRepository, declarationsWriter, feedListeners)
    private val saved = mutableListOf<ChatMessage>()
    private val announced = mutableListOf<ChatMessage>()

    private suspend fun store(message: ChatMessage): Boolean {
        assertTrue("a new message is stored in the transaction", inTransaction)
        saved += message
        return true
    }

    @Before
    fun setUp() {
        coEvery { chatRoomRepository.roomExists(room) } returns true
        coEvery { chatMessageRepository.getMessageById(any(), any(), any()) } returns null
        coEvery { chatMessageRepository.removeMessage(any()) } answers { if (!inTransaction) writesOutsideTransaction += "removeMessage" }
    }

    @Test
    fun `FEED-NEW-001 a new message is stored under an id of its room`() = runBlocking<Unit> {
        val outcome = apply(ProductFeedUpdateModel.New(productMessage("m1", participant = "alice")), ChatFeedChange.New, "m1")

        assertEquals(ChatFeedOutcome.Applied, outcome)
        val message = saved.single()
        assertEquals(stored("m1"), message.id)
        assertEquals(ChatMessage.Status.NEW, message.status)
        assertTrue(message.origin is ChatMessageOrigin.Extension)
        assertEquals(saved, announced)
    }

    @Test
    fun `a stored message is announced after the transaction committed`() = runBlocking<Unit> {
        val announcedInTransaction = mutableListOf<Boolean>()

        val outcome = applier.apply(
            extensionId,
            room,
            prepared(ChatFeedChange.New, "m1"),
            persist = true,
            ProductFeedUpdateModel.New(productMessage("m1")),
            decoder,
            store = ::store,
            announce = { announcedInTransaction += inTransaction },
        )

        assertEquals(ChatFeedOutcome.Applied, outcome.getOrNull())
        assertEquals(listOf(false), announcedInTransaction)
    }

    @Test
    fun `a message of a rolled-back update is never announced`() = runBlocking<Unit> {
        val failure = IllegalStateException("commit failed")
        val result = applier.apply(
            extensionId,
            room,
            prepared(ChatFeedChange.New, "m1"),
            persist = true,
            ProductFeedUpdateModel.New(productMessage("m1")),
            decoder,
            store = { message ->
                saved += message
                throw failure
            },
            announce = { announced += it },
        )

        assertEquals(failure, result.exceptionOrNull())
        assertTrue(announced.isEmpty())
    }

    @Test
    fun `OPEN-REPLY-MISSING a new message keeps the reply it finds in the room and drops one it does not`() = runBlocking<Unit> {
        val target = productStored("q1")
        withStoredMessage(target)

        apply(ProductFeedUpdateModel.New(productMessage("m1")), ChatFeedChange.New, "m1", replyTo = "q1")
        apply(ProductFeedUpdateModel.New(productMessage("m2")), ChatFeedChange.New, "m2", replyTo = "gone")

        assertEquals(listOf(target.id, null), saved.map { it.replyToMessageId })
    }

    @Test
    fun `FEED-NEW-002 a new message with an id the room holds is a duplicate`() = runBlocking<Unit> {
        withStoredMessage(productStored("m1"))

        assertRefused(HostChatUpdateFeedError.DUPLICATE_MESSAGE, apply(ProductFeedUpdateModel.New(productMessage("m1")), ChatFeedChange.New, "m1"))
        assertTrue(saved.isEmpty())
    }

    @Test
    fun `FEED-NEW-003 a message of another room with the same id is not this room's message`() = runBlocking<Unit> {
        withStoredMessage(message(id = "m1", chatId = otherRoom, origin = ChatMessageOrigin.User))

        assertRefused(HostChatUpdateFeedError.UNKNOWN_MESSAGE, apply(ProductFeedUpdateModel.Replaced(productMessage("m1")), ChatFeedChange.Replaced, "m1"))
    }

    @Test
    fun `FEED-OWN-001 an update that names the user is refused before any write`() = runBlocking<Unit> {
        val update = ProductFeedUpdateModel.New(productMessage("m1", participant = "user"))

        assertRefused(HostChatUpdateFeedError.NOT_OWNER, apply(update, ChatFeedChange.New, "m1", namesTheUser = true))
        assertTrue(saved.isEmpty())
    }

    @Test
    fun `FEED-EDIT-001 and FEED-EDIT-004 an edit replaces the body in place and keeps one revision`() = runBlocking<Unit> {
        val stored = productStored("m1")
        withStoredMessage(stored)
        val body = ChatMessage.Content.Text("longer answer")

        assertEquals(ChatFeedOutcome.Applied, apply(ProductFeedUpdateModel.Edited("m1", body, editedAt = 7), ChatFeedChange.Edited(7uL), "m1"))

        coVerifyOrder {
            chatMessageRepository.updateMessageContent(stored.id, body, decoder)
            messageRevisionRepository.deleteRevisions(stored.id)
            messageRevisionRepository.saveRevision(stored.id, body, room, 7, decoder)
        }
    }

    @Test
    fun `FEED-EDIT-002 an edit of a message of the user is refused`() = runBlocking<Unit> {
        withStoredMessage(message(id = "u1", chatId = room, origin = ChatMessageOrigin.User))

        val outcome = apply(ProductFeedUpdateModel.Edited("u1", ChatMessage.Content.Text("x"), 1), ChatFeedChange.Edited(1uL), "u1")

        assertRefused(HostChatUpdateFeedError.NOT_OWNER, outcome)
        coVerify(exactly = 0) { chatMessageRepository.updateMessageContent(any(), any(), any()) }
    }

    @Test
    fun `FEED-EDIT-003 an edit of a message that is not there is refused`() = runBlocking<Unit> {
        val outcome = apply(ProductFeedUpdateModel.Edited("m9", ChatMessage.Content.Text("x"), 1), ChatFeedChange.Edited(1uL), "m9")

        assertRefused(HostChatUpdateFeedError.UNKNOWN_MESSAGE, outcome)
    }

    @Test
    fun `ADAPT-TXN-001 a failed write fails the update inside the transaction`() = runBlocking<Unit> {
        withStoredMessage(productStored("m1"))
        val failure = IllegalStateException("disk full")
        coEvery { messageRevisionRepository.deleteRevisions(any()) } answers {
            assertTrue("the write runs in the transaction", inTransaction)
            throw failure
        }

        val result = applier.apply(
            extensionId,
            room,
            prepared(ChatFeedChange.Edited(7uL), "m1"),
            persist = true,
            ProductFeedUpdateModel.Edited("m1", ChatMessage.Content.Text("b"), 7),
            decoder,
            store = ::store,
            announce = { announced += it },
        )

        assertEquals(failure, result.exceptionOrNull())
        coVerify(exactly = 0) { messageRevisionRepository.saveRevision(any(), any(), any(), any(), any()) }
    }

    @Test
    fun `FEED-REPL-001 a replaced message takes the new body and reply without an edit mark`() = runBlocking<Unit> {
        val stored = productStored("m1")
        val quoted = productStored("q1")
        withStoredMessage(stored)
        withStoredMessage(quoted)

        val outcome = apply(ProductFeedUpdateModel.Replaced(productMessage("m1")), ChatFeedChange.Replaced, "m1", replyTo = "q1")

        assertEquals(ChatFeedOutcome.Applied, outcome)
        coVerify { chatMessageRepository.updateMessageContent(stored.id, match { (it as ChatMessage.Content.Text).text == "hi" }, decoder) }
        coVerify { chatMessageRepository.updateReplyTo(stored.id, quoted.id) }
        coVerify(exactly = 0) { messageRevisionRepository.saveRevision(any(), any(), any(), any(), any()) }
    }

    @Test
    fun `FEED-REPL-002 a replacement of a message of the user is refused`() = runBlocking<Unit> {
        withStoredMessage(message(id = "u1", chatId = room, origin = ChatMessageOrigin.User))

        assertRefused(HostChatUpdateFeedError.NOT_OWNER, apply(ProductFeedUpdateModel.Replaced(productMessage("u1")), ChatFeedChange.Replaced, "u1"))
    }

    @Test
    fun `FEED-DEL-001 a deleted message of the product leaves the room in the transaction`() = runBlocking<Unit> {
        val stored = productStored("m1")
        withStoredMessage(stored)

        assertEquals(ChatFeedOutcome.Applied, apply(ProductFeedUpdateModel.Deleted("m1"), ChatFeedChange.Deleted, "m1"))

        coVerify { chatMessageRepository.removeMessage(stored.id) }
        assertTrue(writesOutsideTransaction.isEmpty())
    }

    @Test
    fun `FEED-DEL-002 a deletion of a message of the user is refused`() = runBlocking<Unit> {
        withStoredMessage(message(id = "u1", chatId = room, origin = ChatMessageOrigin.User))

        assertRefused(HostChatUpdateFeedError.NOT_OWNER, apply(ProductFeedUpdateModel.Deleted("u1"), ChatFeedChange.Deleted, "u1"))
        coVerify(exactly = 0) { chatMessageRepository.removeMessage(any()) }
    }

    @Test
    fun `FEED-DEL-003 a deletion of a message that is not there is refused`() = runBlocking<Unit> {
        assertRefused(HostChatUpdateFeedError.UNKNOWN_MESSAGE, apply(ProductFeedUpdateModel.Deleted("m9"), ChatFeedChange.Deleted, "m9"))
    }

    // The reaction table keeps one row an emoji for all the participants of the product (OPEN-REACT-IDENTITY).
    @Test
    fun `FEED-REACT-002 a reaction of a participant is stored as a reaction of the product`() = runBlocking<Unit> {
        val stored = productStored("m1")
        withStoredMessage(stored)
        val reaction = slot<ChatMessageReaction>()
        coEvery { chatMessageRepository.addReaction(capture(reaction), room) } returns Unit

        val outcome = apply(ProductFeedUpdateModel.ReactionPlaced("m1", "alice", "🔥"), ChatFeedChange.ReactionPlaced("alice", "🔥"), "m1")

        assertEquals(ChatFeedOutcome.Applied, outcome)
        assertEquals(stored.id to "🔥", reaction.captured.messageId to reaction.captured.content.emoji)
        assertTrue(reaction.captured.origin is ChatMessageOrigin.Extension)
    }

    @Test
    fun `FEED-REACT-003 a reaction on a message of the user is applied`() = runBlocking<Unit> {
        withStoredMessage(message(id = "u1", chatId = room, origin = ChatMessageOrigin.User))

        val outcome = apply(ProductFeedUpdateModel.ReactionPlaced("u1", "alice", "❤️"), ChatFeedChange.ReactionPlaced("alice", "❤️"), "u1")

        assertEquals(ChatFeedOutcome.Applied, outcome)
        coVerify { chatMessageRepository.addReaction(any(), room) }
    }

    @Test
    fun `FEED-REACT-001 a reaction on a message that is not there is refused`() = runBlocking<Unit> {
        val outcome = apply(ProductFeedUpdateModel.ReactionPlaced("m9", "alice", "🔥"), ChatFeedChange.ReactionPlaced("alice", "🔥"), "m9")

        assertRefused(HostChatUpdateFeedError.UNKNOWN_MESSAGE, outcome)
    }

    @Test
    fun `FEED-STATUS-002 a status change of a message of the product is accepted and stores nothing`() = runBlocking<Unit> {
        withStoredMessage(productStored("m1"))

        val outcome = apply(
            ProductFeedUpdateModel.StatusChanged("m1", ProductMessageStatusModel.READ),
            ChatFeedChange.StatusChanged(ChatMessageStatus.READ),
            "m1",
        )

        assertEquals(ChatFeedOutcome.Applied, outcome)
        coVerify(exactly = 0) { chatMessageRepository.updateMessageStatus(any(), any()) }
    }

    // The native status of the room screen stays as it was: delivered and read both show the double tick.
    @Test
    fun `FEED-STATUS-003 a status change of a message of the user is the status that the user sees`() = runBlocking<Unit> {
        withStoredMessage(message("u1", room, ChatMessageOrigin.User))

        for ((status, stored) in listOf(
            ChatMessageStatus.SENT to ChatMessage.Status.IS_SENT,
            ChatMessageStatus.DELIVERED to ChatMessage.Status.IS_READ,
            ChatMessageStatus.READ to ChatMessage.Status.IS_READ,
            ChatMessageStatus.FAILED to ChatMessage.Status.DELIVERY_FAILED,
            ChatMessageStatus.PREPARING to ChatMessage.Status.NEW,
        )) {
            val update = ProductFeedUpdateModel.StatusChanged("u1", ProductMessageStatusModel.SENT)
            assertEquals(ChatFeedOutcome.Applied, apply(update, ChatFeedChange.StatusChanged(status), "u1"))
            coVerify { chatMessageRepository.updateMessageStatus("u1", stored) }
        }
    }

    @Test
    fun `FEED-ROOM-003 an update for a room that is gone is an unknown room`() = runBlocking<Unit> {
        coEvery { chatRoomRepository.roomExists(room) } returns false

        assertRefused(HostChatUpdateFeedError.UNKNOWN_ROOM, apply(ProductFeedUpdateModel.Deleted("m1"), ChatFeedChange.Deleted, "m1"))
    }

    @Test
    fun `FEED-PERSIST-001 an update of a room whose product keeps the messages goes to the open screen only`() = runBlocking<Unit> {
        val update = ProductFeedUpdateModel.New(productMessage("p1"))
        coEvery { feedListeners.deliver(room, update) } answers {
            assertFalse("the screen takes the update after the transaction", inTransaction)
            true
        }

        val outcome = applier.apply(extensionId, room, prepared(ChatFeedChange.New, "p1"), persist = false, update, decoder, store = ::store, announce = { announced += it })

        assertEquals(ChatFeedOutcome.Applied, outcome.getOrNull())
        assertTrue(saved.isEmpty())
        coVerify(exactly = 0) { chatMessageRepository.getMessageById(any(), any(), any()) }
        coVerify { feedListeners.deliver(room, update) }
    }

    private suspend fun apply(
        update: ProductFeedUpdateModel,
        change: ChatFeedChange,
        messageId: String,
        replyTo: String? = null,
        namesTheUser: Boolean = false,
    ): ChatFeedOutcome {
        val result = applier.apply(extensionId, room, prepared(change, messageId, replyTo, namesTheUser), persist = true, update, decoder, store = ::store, announce = { announced += it })
        return result.getOrElse { throw AssertionError("expected an outcome", it) }
    }

    private fun prepared(change: ChatFeedChange, messageId: String, replyTo: String? = null, namesTheUser: Boolean = false) = PreparedChatFeedUpdate(
        change = change,
        target = ids(messageId),
        replyTo = replyTo?.let(::ids),
        namesTheUser = namesTheUser,
    )

    // The id of a pushed message, written out in the format the core pins: `<chat key>/<message id>`.
    private fun stored(messageId: String) = "$chatKey/$messageId"

    private fun ids(messageId: String) = ChatStoredMessageIds(pushedId = stored(messageId), bareId = messageId)

    private fun withStoredMessage(message: ChatMessage) {
        coEvery { chatMessageRepository.getMessageById(any(), message.id, any()) } returns message
    }

    private fun productMessage(id: String, participant: String = "product") = ProductRoomMessage(
        messageId = id,
        participantId = participant,
        timestamp = 5,
        content = ChatMessage.Content.Text("hi"),
        status = ProductMessageStatusModel.SENT,
        replyTo = null,
        editedAt = null,
        reactions = emptyList(),
        request = false,
    )

    private fun productStored(id: String) = message(stored(id), room, ChatMessageOrigin.Extension(extensionId))

    private fun message(id: String, chatId: ChatId, origin: ChatMessageOrigin) = ChatMessage(
        id = id,
        chatId = chatId,
        timestamp = 1,
        origin = origin,
        content = ChatMessage.Content.Text("hi"),
        status = ChatMessage.Status.IS_READ,
        sortOrder = null,
    )

    private fun assertRefused(error: HostChatUpdateFeedError, outcome: ChatFeedOutcome) {
        assertEquals(ChatFeedOutcome.Refused(error), outcome)
    }
}
