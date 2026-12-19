package io.paritytech.polkadotapp.feature_chats_impl.data.rustchat

import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.isUser
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatFailedSend
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatPagingState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatPageEdgeUiState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.toUi
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatOutboxFailure
import uniffi.truapi.ChatOutboxStatus
import uniffi.truapi.ChatReactionSummary
import uniffi.truapi.ChatReply
import uniffi.truapi.ChatReplyPreview
import uniffi.truapi.NativeProductRoomEdge
import uniffi.truapi.NativeProductRoomMessage
import uniffi.truapi.NativeProductRoomReadiness
import uniffi.truapi.NativeProductRoomWindow
import uniffi.truapi.ChatMessage as CoreChatMessage
import uniffi.truapi.ChatMessageOrigin as CoreChatMessageOrigin

/** The feed draws the core's window of a room whose product keeps its messages as it draws a room the store keeps. */
class ProductKeptWindowMappersTest {
    private val extensionId = "ProductBot_kept.dot"
    private val chatId = ChatId.forExtensionRoom(extensionId, "conversation")

    @Test
    fun `only a ready page without messages can show the room placeholder`() {
        val cached = shown(message("cached", from = "contact", ChatMessageStatus.DELIVERED), unread = true)
        for (readiness in NativeProductRoomReadiness.entries) {
            val empty = window().copy(readiness = readiness).toMessagePage(chatId, extensionId)
            val populated = window(cached).copy(readiness = readiness).toMessagePage(chatId, extensionId)

            assertEquals(readiness == NativeProductRoomReadiness.READY, empty.isEmptyRoom)
            assertEquals(false, populated.isEmptyRoom)
            assertEquals(readiness == NativeProductRoomReadiness.READY, populated.isReady)
            assertEquals("cached", populated.messages.single().id)
        }
    }

    @Test
    fun `the window lists newest first, with the user's status and the other person's unread mark`() {
        val window = window(
            shown(message("c1", from = "contact", ChatMessageStatus.DELIVERED), unread = false),
            shown(message("u1", from = "user", ChatMessageStatus.SENT, replyTo = "c1"), unread = false),
            shown(message("c2", from = "contact", ChatMessageStatus.DELIVERED), unread = true),
        )

        val drawn = window.toChatMessages(chatId, extensionId).map { it.drawn() }

        assertEquals(
            listOf(
                Drawn("c2", author = extensionId, ChatMessage.Status.NEW, "c2", replyTo = null),
                Drawn("u1", author = "user", ChatMessage.Status.IS_SENT, "u1", replyTo = "c1"),
                Drawn("c1", author = extensionId, ChatMessage.Status.IS_READ, "c1", replyTo = null),
            ),
            drawn,
        )
    }

    @Test
    fun `reactions and edit marks come from the window, only for the messages that have them`() {
        val reacted = message("c1", from = "contact", ChatMessageStatus.DELIVERED)
            .copy(reactions = listOf(ChatReactionSummary(emoji = "👍", count = 2u, reactedByUser = true, unseen = false)))
        val edited = message("u1", from = "user", ChatMessageStatus.SENT).copy(editedAt = 9uL)
        val window = window(shown(reacted, unread = false), shown(edited, unread = false))

        assertEquals(
            mapOf("c1" to listOf(ChatMessageUiModel.Reaction(count = 2, emoji = "👍", reactedByUser = true))),
            window.toReactionSummaries(),
        )
        assertEquals(mapOf("u1" to 9L), window.toRevisions(chatId, extensionId).mapValues { it.value.timestamp })
    }

    @Test
    fun `a failed page is asked again when the user comes near its end`() {
        val paging = window(older = NativeProductRoomEdge.FAILED, newer = NativeProductRoomEdge.LOADING).toPaging()

        assertEquals(ChatPagingState(ChatPagingState.Edge.FAILED, ChatPagingState.Edge.LOADING), paging)
        assertEquals(listOf(ChatPageEdgeUiState.MORE, ChatPageEdgeUiState.LOADING), listOf(paging.older.toUi(), paging.newer.toUi()))
    }

    /**
     * A message on its way and one that failed must look different, and a failed one must say what the user can do:
     * only a message that gave up can go again under its id, and only a stale one as a new message.
     */
    @Test
    fun `the outbox shows a message on its way apart from one that failed`() {
        val window = window(
            shown(message("sending", from = "user", ChatMessageStatus.PREPARING), ChatOutboxStatus.Sending),
            shown(
                message("gave-up", from = "user", ChatMessageStatus.FAILED),
                ChatOutboxStatus.Failed(ChatOutboxFailure.GaveUp, retryable = true),
            ),
            shown(
                message("stale", from = "user", ChatMessageStatus.FAILED),
                ChatOutboxStatus.Failed(ChatOutboxFailure.Stale, retryable = false),
            ),
            shown(
                message("refused", from = "user", ChatMessageStatus.FAILED),
                ChatOutboxStatus.Failed(ChatOutboxFailure.Refused(productReason = null), retryable = false),
            ),
        )

        assertEquals(
            listOf(
                ChatMessage.Status.DELIVERY_FAILED,
                ChatMessage.Status.DELIVERY_FAILED,
                ChatMessage.Status.DELIVERY_FAILED,
                ChatMessage.Status.PROCESSING,
            ),
            window.toChatMessages(chatId, extensionId).map { it.status },
        )
        assertEquals(
            mapOf(
                "gave-up" to ChatFailedSend(canRetry = true, canSendAgain = false),
                "stale" to ChatFailedSend(canRetry = false, canSendAgain = true),
                "refused" to ChatFailedSend(canRetry = false, canSendAgain = false),
            ),
            window.toFailedSends(),
        )
    }

    @Test
    fun `a message from the other participant never offers outbox actions`() {
        val peer = message("peer", from = "peer", ChatMessageStatus.FAILED)
        val failure = ChatOutboxStatus.Failed(ChatOutboxFailure.GaveUp, retryable = true)

        assertEquals(emptyMap<String, ChatFailedSend>(), window(shown(peer, failure)).toFailedSends())
    }

    @Test
    fun `a reply whose message is outside the window quotes what the product gave, or that the message is gone`() {
        val window = window(
            shown(message("c1", from = "contact", ChatMessageStatus.DELIVERED), unread = false),
            shown(message("u1", from = "user", ChatMessageStatus.SENT, replyTo = "c1", quoting = "stale" by "contact"), unread = false),
            shown(message("u2", from = "user", ChatMessageStatus.SENT, replyTo = "c0", quoting = "the first message" by "contact"), unread = false),
            shown(message("c2", from = "contact", ChatMessageStatus.DELIVERED, replyTo = "u0", quoting = "my first message" by "user"), unread = false),
            shown(message("c3", from = "contact", ChatMessageStatus.DELIVERED, replyTo = "c9"), unread = false),
        )

        val quotes = window.toReplyQuotes(chatId, extensionId)

        assertEquals(
            mapOf(
                "c0" to Drawn("c0", author = extensionId, ChatMessage.Status.IS_READ, "the first message", replyTo = null),
                "u0" to Drawn("u0", author = "user", ChatMessage.Status.IS_SENT, "my first message", replyTo = null),
            ),
            quotes.quoted.mapValues { it.value.drawn() },
        )
        assertEquals(setOf("c9"), quotes.unavailable)
    }

    private data class Drawn(
        val id: String,
        /** `user`, or the extension that wrote the message. */
        val author: String?,
        val status: ChatMessage.Status,
        val text: String?,
        val replyTo: String?,
    )

    private fun ChatMessage.drawn() = Drawn(
        id = id,
        author = if (origin.isUser()) "user" else (origin as? ChatMessageOrigin.Extension)?.extensionId,
        status = status,
        text = (content as? ChatMessage.Content.Text)?.text,
        replyTo = replyToMessageId,
    )

    private fun window(
        vararg messages: NativeProductRoomMessage,
        older: NativeProductRoomEdge = NativeProductRoomEdge.END,
        newer: NativeProductRoomEdge = NativeProductRoomEdge.END,
    ) = NativeProductRoomWindow(
        messages = messages.toList(),
        older = older,
        newer = newer,
        readiness = NativeProductRoomReadiness.READY,
    )

    private fun shown(message: CoreChatMessage, unread: Boolean) = NativeProductRoomMessage(message = message, unread = unread, outbox = null)

    private fun shown(message: CoreChatMessage, outbox: ChatOutboxStatus) =
        NativeProductRoomMessage(message = message, unread = false, outbox = outbox)

    /** A quote's text and the participant that wrote the quoted message. */
    private infix fun String.by(participantId: String) = ChatReplyPreview(
        origin = CoreChatMessageOrigin(participantId = participantId),
        body = ChatMessageBody.Text(this),
    )

    private fun message(
        messageId: String,
        from: String,
        status: ChatMessageStatus,
        replyTo: String? = null,
        quoting: ChatReplyPreview? = null,
    ) = CoreChatMessage(
        messageId = messageId,
        origin = CoreChatMessageOrigin(participantId = from),
        timestamp = 1uL,
        body = ChatMessageBody.Text(messageId),
        status = status,
        reply = replyTo?.let { ChatReply(messageId = it, preview = quoting) },
        editedAt = null,
        reactions = emptyList(),
        request = false,
    )
}
