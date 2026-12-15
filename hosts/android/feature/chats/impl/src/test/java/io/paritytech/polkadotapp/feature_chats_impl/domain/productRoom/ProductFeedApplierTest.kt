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
import uniffi.truapi.ChatDeclarationsLayout
import uniffi.truapi.ChatFeedApply
import uniffi.truapi.ChatFeedApplyOutcome
import uniffi.truapi.ChatFeedMatches
import uniffi.truapi.ChatFeedRead
import uniffi.truapi.ChatFeedRoomSnapshot
import uniffi.truapi.ChatFeedSnapshot
import uniffi.truapi.ChatFeedUpdate
import uniffi.truapi.ChatFeedWrite
import uniffi.truapi.ChatMessageAuthor
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatStoredMessage
import uniffi.truapi.chatStoredMessageId
import uniffi.truapi.encodeChatRoomConfig

// The store reads the room for the core, and makes the write the core decided only if the room still reads as the
// core read it. The decisions themselves are the core's, tested there. Each test names the shared acceptance case it
// covers.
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
    private var storedConfig: ByteArray? = null
    private val declarationsWriter = object : ChatRoomDeclarationsWriter by mockk(relaxed = true) {
        override suspend fun storedConfig(chatId: ChatId): ByteArray? = storedConfig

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
    fun `the snapshot holds the pushed and the bare message of each id apart`() = runBlocking<Unit> {
        val pushed = productStored("m1")
        val bare = message("m1", room, ChatMessageOrigin.User)
        val quoted = productStored("q1")
        listOf(pushed, bare, quoted).forEach(::withStoredMessage)

        assertEquals(
            roomSnapshot(
                target = ChatFeedMatches(pushed = stored(pushed, ChatMessageAuthor.PRODUCT), bare = stored(bare, ChatMessageAuthor.USER)),
                replyTo = ChatFeedMatches(pushed = stored(quoted, ChatMessageAuthor.PRODUCT), bare = null),
            ),
            snapshotOf(ChatFeedRead(messageId = "m1", replyTo = "q1")),
        )
    }

    @Test
    fun `FEED-NEW-003 a message of another room with the same id is not in the snapshot`() = runBlocking<Unit> {
        withStoredMessage(message(id = "m1", chatId = otherRoom, origin = ChatMessageOrigin.User))

        assertEquals(roomSnapshot(), snapshotOf(ChatFeedRead(messageId = "m1", replyTo = null)))
    }

    @Test
    fun `FEED-ROOM-003 a room that is gone reads as no room`() = runBlocking<Unit> {
        coEvery { chatRoomRepository.roomExists(room) } returns false

        assertEquals(ChatFeedSnapshot(room = null), snapshotOf(ChatFeedRead(messageId = "m1", replyTo = null)))
    }

    // The write checks the configuration with the messages, so a room that moved to `productSource` after the core
    // read it is decided again.
    @Test
    fun `the snapshot carries the configuration the room has now`() = runBlocking<Unit> {
        storedConfig = encodeChatRoomConfig(ChatRoomConfig(productSource = true, reactionDetails = false), ChatDeclarationsLayout.ANDROID_ROOM)

        assertEquals(roomSnapshot(persist = false), snapshotOf(ChatFeedRead(messageId = "m1", replyTo = null)))
    }

    @Test
    fun `a room that changed since the read is answered as it is now, and nothing is written or announced`() = runBlocking<Unit> {
        val read = ChatFeedRead(messageId = "m1", replyTo = null)
        val expected = snapshotOf(read)
        withStoredMessage(productStored("m1"))

        val outcome = applyIfCurrent(
            ChatFeedApply(read, expected, ChatFeedWrite.Insert(chatStoredMessageId(chatKey, "m1"), null), anyUpdate("m1")),
            ProductFeedUpdateModel.New(productMessage("m1")),
        )

        assertEquals(ChatFeedApplyOutcome.Changed(roomSnapshot(target = ChatFeedMatches(stored(productStored("m1"), ChatMessageAuthor.PRODUCT), null))), outcome)
        assertTrue(saved.isEmpty())
        assertTrue(announced.isEmpty())
    }

    @Test
    fun `FEED-NEW-001 a new message is stored under the id the core gave, and announced after the commit`() = runBlocking<Unit> {
        val announcedInTransaction = mutableListOf<Boolean>()
        val storedId = chatStoredMessageId(chatKey, "m1")

        val outcome = write(
            ChatFeedWrite.Insert(storedId, null),
            ProductFeedUpdateModel.New(productMessage("m1", participant = "alice")),
            announce = { announced += it; announcedInTransaction += inTransaction },
        )

        assertEquals(ChatFeedApplyOutcome.Committed, outcome)
        val message = saved.single()
        assertEquals(storedId, message.id)
        assertEquals(ChatMessage.Status.NEW, message.status)
        assertTrue(message.origin is ChatMessageOrigin.Extension)
        assertEquals(saved, announced)
        assertEquals(listOf(false), announcedInTransaction)
    }

    @Test
    fun `a message of a rolled-back write is never announced`() = runBlocking<Unit> {
        val failure = IllegalStateException("commit failed")
        val read = ChatFeedRead(messageId = "m1", replyTo = null)
        val result = applier.applyIfCurrent(
            extensionId,
            room,
            ChatFeedApply(read, snapshotOf(read), ChatFeedWrite.Insert(chatStoredMessageId(chatKey, "m1"), null), anyUpdate("m1")),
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
    fun `a new message keeps the reply the core found`() = runBlocking<Unit> {
        val quoted = productStored("q1")
        withStoredMessage(quoted)

        write(ChatFeedWrite.Insert(chatStoredMessageId(chatKey, "m1"), quoted.id), ProductFeedUpdateModel.New(productMessage("m1")), replyTo = "q1")

        assertEquals(listOf(quoted.id), saved.map { it.replyToMessageId })
    }

    @Test
    fun `FEED-EDIT-001 and FEED-EDIT-004 an edit replaces the body in place and keeps one revision`() = runBlocking<Unit> {
        val stored = productStored("m1")
        withStoredMessage(stored)
        val body = ChatMessage.Content.Text("longer answer")

        assertEquals(ChatFeedApplyOutcome.Committed, write(ChatFeedWrite.Edit(stored.id, 7uL), ProductFeedUpdateModel.Edited("m1", body, editedAt = 7)))

        coVerifyOrder {
            chatMessageRepository.updateMessageContent(stored.id, body, decoder)
            messageRevisionRepository.deleteRevisions(stored.id)
            messageRevisionRepository.saveRevision(stored.id, body, room, 7, decoder)
        }
    }

    @Test
    fun `ADAPT-TXN-001 a failed write fails the update inside the transaction`() = runBlocking<Unit> {
        val stored = productStored("m1")
        withStoredMessage(stored)
        val failure = IllegalStateException("disk full")
        coEvery { messageRevisionRepository.deleteRevisions(any()) } answers {
            assertTrue("the write runs in the transaction", inTransaction)
            throw failure
        }

        val result = runCatching { write(ChatFeedWrite.Edit(stored.id, 7uL), ProductFeedUpdateModel.Edited("m1", ChatMessage.Content.Text("b"), 7)) }

        assertEquals(failure, result.exceptionOrNull()?.cause)
        coVerify(exactly = 0) { messageRevisionRepository.saveRevision(any(), any(), any(), any(), any()) }
    }

    @Test
    fun `FEED-REPL-001 a replaced message takes the new body and reply without an edit mark`() = runBlocking<Unit> {
        val stored = productStored("m1")
        val quoted = productStored("q1")
        withStoredMessage(stored)
        withStoredMessage(quoted)

        val outcome = write(ChatFeedWrite.Replace(stored.id, quoted.id), ProductFeedUpdateModel.Replaced(productMessage("m1")), replyTo = "q1")

        assertEquals(ChatFeedApplyOutcome.Committed, outcome)
        coVerify { chatMessageRepository.updateMessageContent(stored.id, match { (it as ChatMessage.Content.Text).text == "hi" }, decoder) }
        coVerify { chatMessageRepository.updateReplyTo(stored.id, quoted.id) }
        coVerify(exactly = 0) { messageRevisionRepository.saveRevision(any(), any(), any(), any(), any()) }
    }

    @Test
    fun `FEED-DEL-001 a deleted message of the product leaves the room in the transaction`() = runBlocking<Unit> {
        val stored = productStored("m1")
        withStoredMessage(stored)

        assertEquals(ChatFeedApplyOutcome.Committed, write(ChatFeedWrite.Delete(stored.id), ProductFeedUpdateModel.Deleted("m1")))

        coVerify { chatMessageRepository.removeMessage(stored.id) }
        assertTrue(writesOutsideTransaction.isEmpty())
    }

    // The reaction table keeps one row an emoji for all the participants of the product (OPEN-REACT-IDENTITY).
    @Test
    fun `FEED-REACT-002 a reaction of a participant is stored as a reaction of the product`() = runBlocking<Unit> {
        val stored = productStored("m1")
        withStoredMessage(stored)
        val reaction = slot<ChatMessageReaction>()
        coEvery { chatMessageRepository.addReaction(capture(reaction), room) } returns Unit

        val outcome = write(ChatFeedWrite.PlaceReaction(stored.id, "alice", "🔥"), ProductFeedUpdateModel.ReactionPlaced("m1", "alice", "🔥"))

        assertEquals(ChatFeedApplyOutcome.Committed, outcome)
        assertEquals(stored.id to "🔥", reaction.captured.messageId to reaction.captured.content.emoji)
        assertTrue(reaction.captured.origin is ChatMessageOrigin.Extension)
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
            assertEquals(ChatFeedApplyOutcome.Committed, write(ChatFeedWrite.SetStatus("u1", status), update, messageId = "u1"))
            coVerify { chatMessageRepository.updateMessageStatus("u1", stored) }
        }
    }

    @Test
    fun `FEED-PERSIST-001 an update the core shows only goes to the open screen after the transaction`() = runBlocking<Unit> {
        storedConfig = encodeChatRoomConfig(ChatRoomConfig(productSource = true, reactionDetails = false), ChatDeclarationsLayout.ANDROID_ROOM)
        val update = ProductFeedUpdateModel.New(productMessage("p1"))
        coEvery { feedListeners.deliver(room, update) } answers {
            assertFalse("the screen takes the update after the transaction", inTransaction)
            true
        }

        val outcome = write(ChatFeedWrite.ShowOnly, update, messageId = "p1")

        assertEquals(ChatFeedApplyOutcome.Committed, outcome)
        assertTrue(saved.isEmpty())
        coVerify { feedListeners.deliver(room, update) }
    }

    private suspend fun snapshotOf(read: ChatFeedRead): ChatFeedSnapshot =
        applier.read(extensionId, room, read, decoder).getOrElse { throw AssertionError("expected a snapshot", it) }

    private suspend fun applyIfCurrent(apply: ChatFeedApply, update: ProductFeedUpdateModel): ChatFeedApplyOutcome =
        applier.applyIfCurrent(extensionId, room, apply, update, decoder, store = ::store, announce = { announced += it })
            .getOrElse { throw AssertionError("expected an outcome", it) }

    /** Reads the room as the core does, then asks for [write] with that snapshot. */
    private suspend fun write(
        write: ChatFeedWrite,
        update: ProductFeedUpdateModel,
        messageId: String = "m1",
        replyTo: String? = null,
        announce: (ChatMessage) -> Unit = { announced += it },
    ): ChatFeedApplyOutcome {
        val read = ChatFeedRead(messageId = messageId, replyTo = replyTo)
        val apply = ChatFeedApply(read, snapshotOf(read), write, anyUpdate(messageId))
        return applier.applyIfCurrent(extensionId, room, apply, update, decoder, store = ::store, announce = announce)
            .getOrElse { throw AssertionError("expected an outcome", it) }
    }

    private fun roomSnapshot(
        persist: Boolean = true,
        target: ChatFeedMatches = ChatFeedMatches(pushed = null, bare = null),
        replyTo: ChatFeedMatches = ChatFeedMatches(pushed = null, bare = null),
    ) = ChatFeedSnapshot(room = ChatFeedRoomSnapshot(chatKey = chatKey, persist = persist, target = target, replyTo = replyTo))

    // The store writes the body of the update model it is given; the core's copy of the update only travels with the
    // write.
    private fun anyUpdate(messageId: String) = ChatFeedUpdate.Deleted(messageId)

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

    private fun productStored(id: String) = message(chatStoredMessageId(chatKey, id), room, ChatMessageOrigin.Extension(extensionId))

    private fun message(id: String, chatId: ChatId, origin: ChatMessageOrigin) = ChatMessage(
        id = id,
        chatId = chatId,
        timestamp = 1,
        origin = origin,
        content = ChatMessage.Content.Text("hi"),
        status = ChatMessage.Status.IS_READ,
        sortOrder = null,
    )

    private fun stored(message: ChatMessage, author: ChatMessageAuthor) = ChatStoredMessage(storedId = message.id, author = author)
}
