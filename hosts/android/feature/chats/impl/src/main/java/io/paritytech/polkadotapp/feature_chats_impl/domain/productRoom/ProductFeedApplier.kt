package io.paritytech.polkadotapp.feature_chats_impl.domain.productRoom

import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageReaction
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageReactionContent
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductFeedListeners
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductFeedUpdateModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductMessageIds
import io.paritytech.polkadotapp.feature_chats_impl.data.declarations.ChatRoomDeclarationsWriter
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRoomRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.CustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.MessageRevisionRepository
import timber.log.Timber
import uniffi.truapi.ChatFeedApply
import uniffi.truapi.ChatFeedApplyOutcome
import uniffi.truapi.ChatFeedMatches
import uniffi.truapi.ChatFeedRead
import uniffi.truapi.ChatFeedRoomSnapshot
import uniffi.truapi.ChatFeedSnapshot
import uniffi.truapi.ChatFeedWrite
import uniffi.truapi.ChatMessageAuthor
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatStoredMessage
import uniffi.truapi.chatStoredMessageId
import uniffi.truapi.decodeChatRoomConfig
import javax.inject.Inject

/**
 * The store of the feed updates that an extension pushes to one of its rooms (Chat Extension v2, `update_feed`). The
 * core decides each update: it reads a snapshot of the room with [read], and asks for the write with [applyIfCurrent],
 * which reads the room again in its write transaction and writes only if the room still reads as the core read it.
 * This class decides nothing.
 *
 * Two limits of this store stay as they are: every participant of the product writes as the extension, and the
 * reaction table keeps one row an emoji for all of them, so the removal by one participant removes the reaction of all.
 */
class ProductFeedApplier @Inject constructor(
    private val chatMessageRepository: ChatMessageRepository,
    private val messageRevisionRepository: MessageRevisionRepository,
    private val chatRoomRepository: ChatRoomRepository,
    private val declarationsWriter: ChatRoomDeclarationsWriter,
    private val feedListeners: ProductFeedListeners,
) {
    /** The room and the messages [read] names, read in one transaction that ends before this returns. */
    suspend fun read(
        extensionId: ChatExtensionId,
        chatId: ChatId,
        read: ChatFeedRead,
        decoder: CustomContentDecoder,
    ): Result<ChatFeedSnapshot> = runCancellableCatching {
        declarationsWriter.withTransaction { snapshot(extensionId, chatId, read, decoder) }
    }

    /**
     * Makes the write of [apply] if the room still reads as its `expected` snapshot, in one transaction with that read.
     * Otherwise writes nothing and answers the room as it reads now.
     *
     * [store] writes a new message the way the chat engine stores every message, in the transaction, and tells whether
     * it stored it. [announce] tells the rest of the app about a stored message once the transaction committed, so a
     * rolled-back or changed update announces nothing.
     */
    @Suppress("LongParameterList")
    suspend fun applyIfCurrent(
        extensionId: ChatExtensionId,
        chatId: ChatId,
        apply: ChatFeedApply,
        update: ProductFeedUpdateModel,
        decoder: CustomContentDecoder,
        store: suspend (ChatMessage) -> Boolean,
        announce: (ChatMessage) -> Unit,
    ): Result<ChatFeedApplyOutcome> = runCancellableCatching {
        val stored = mutableListOf<ChatMessage>()
        val save: suspend (ChatMessage) -> Unit = { message -> if (store(message)) stored += message }
        val outcome = declarationsWriter.withTransaction {
            val current = snapshot(extensionId, chatId, apply.read, decoder)
            if (current != apply.expected) {
                ChatFeedApplyOutcome.Changed(current)
            } else {
                write(apply.write, extensionId, chatId, update, decoder, save)
                ChatFeedApplyOutcome.Committed
            }
        }

        if (outcome is ChatFeedApplyOutcome.Committed) {
            stored.forEach(announce)
            if (apply.write is ChatFeedWrite.ShowOnly && !feedListeners.deliver(chatId, update)) {
                Timber.d("truapi.chat.updateFeed: no open room shows the update")
            }
        }
        outcome
    }

    private suspend fun snapshot(
        extensionId: ChatExtensionId,
        chatId: ChatId,
        read: ChatFeedRead,
        decoder: CustomContentDecoder,
    ): ChatFeedSnapshot {
        val roomExists = chatId.isExtensionChat(extensionId) && chatRoomRepository.roomExists(chatId)
        if (!roomExists) return ChatFeedSnapshot(room = null)

        val chatKey = ProductMessageIds.chatKey(chatId)
        val productSource = declarationsWriter.storedConfig(chatId)?.let(::decodeChatRoomConfig)?.productSource == true
        val matches: suspend (String) -> ChatFeedMatches = { messageId ->
            ChatFeedMatches(
                pushed = find(chatId, extensionId, chatStoredMessageId(chatKey, messageId), decoder),
                bare = find(chatId, extensionId, messageId, decoder),
            )
        }
        return ChatFeedSnapshot(
            room = ChatFeedRoomSnapshot(
                chatKey = chatKey,
                persist = !productSource,
                target = matches(read.messageId),
                replyTo = read.replyTo?.let { matches(it) } ?: ChatFeedMatches(pushed = null, bare = null),
            ),
        )
    }

    // A product id names a message of this room only, whatever the store holds under the same id elsewhere.
    private suspend fun find(
        chatId: ChatId,
        extensionId: ChatExtensionId,
        storedId: String,
        decoder: CustomContentDecoder,
    ): ChatStoredMessage? = chatMessageRepository.getMessageById(chatId, storedId, decoder)
        ?.takeIf { it.chatId == chatId }
        ?.let { ChatStoredMessage(storedId = it.id, author = it.origin.author(extensionId)) }

    @Suppress("LongParameterList", "CyclomaticComplexMethod")
    private suspend fun write(
        write: ChatFeedWrite,
        extensionId: ChatExtensionId,
        chatId: ChatId,
        update: ProductFeedUpdateModel,
        decoder: CustomContentDecoder,
        save: suspend (ChatMessage) -> Unit,
    ) {
        when (write) {
            is ChatFeedWrite.Insert -> {
                val message = update.requireAs<ProductFeedUpdateModel.New>().message
                save(
                    ChatMessage(
                        id = write.storedId,
                        chatId = chatId,
                        timestamp = message.timestamp,
                        origin = ChatMessageOrigin.Extension(extensionId),
                        content = message.content,
                        status = ChatMessage.Status.NEW,
                        sortOrder = null,
                        replyToMessageId = write.replyTo,
                    ),
                )
            }

            // One revision row carries the "edited" mark, so a product that streams an answer through many edits does
            // not pile up rows.
            is ChatFeedWrite.Edit -> {
                val content = update.requireAs<ProductFeedUpdateModel.Edited>().content
                chatMessageRepository.updateMessageContent(write.storedId, content, decoder)
                messageRevisionRepository.deleteRevisions(write.storedId)
                messageRevisionRepository.saveRevision(write.storedId, content, chatId, write.editedAt.toLong(), decoder)
            }

            is ChatFeedWrite.Replace -> {
                val message = update.requireAs<ProductFeedUpdateModel.Replaced>().message
                chatMessageRepository.updateMessageContent(write.storedId, message.content, decoder)
                chatMessageRepository.updateReplyTo(write.storedId, write.replyTo)
            }

            is ChatFeedWrite.PlaceReaction -> chatMessageRepository.addReaction(reaction(write.storedId, write.emoji, extensionId), chatId)

            is ChatFeedWrite.RemoveReaction ->
                chatMessageRepository.removeMessageReaction(reaction(write.storedId, write.emoji, extensionId), chatId)

            is ChatFeedWrite.SetStatus -> chatMessageRepository.updateMessageStatus(write.storedId, write.status.toUserMessageStatus())

            // The database removes the reactions and the revisions of the message with it.
            is ChatFeedWrite.Delete -> chatMessageRepository.removeMessage(write.storedId)

            ChatFeedWrite.Nothing,
            ChatFeedWrite.ShowOnly -> Unit
        }
    }

    private fun reaction(storedId: String, emoji: String, extensionId: ChatExtensionId) = ChatMessageReaction(
        messageId = storedId,
        content = ChatMessageReactionContent(emoji),
        origin = ChatMessageOrigin.Extension(extensionId),
        timestamp = System.currentTimeMillis(),
    )
}

private inline fun <reified T : ProductFeedUpdateModel> ProductFeedUpdateModel.requireAs(): T =
    this as? T ?: error("the decision for ${this::class.simpleName} does not match the update")

private fun ChatMessageOrigin.author(extensionId: ChatExtensionId): ChatMessageAuthor = when (this) {
    ChatMessageOrigin.User -> ChatMessageAuthor.USER
    is ChatMessageOrigin.Extension -> if (this.extensionId == extensionId) ChatMessageAuthor.PRODUCT else ChatMessageAuthor.OTHER
    is ChatMessageOrigin.Contact -> ChatMessageAuthor.OTHER
}

// Delivered is the double tick of a message that the other side has, as in a chat with a contact.
private fun ChatMessageStatus.toUserMessageStatus(): ChatMessage.Status = when (this) {
    ChatMessageStatus.PREPARING -> ChatMessage.Status.NEW
    ChatMessageStatus.SENT -> ChatMessage.Status.IS_SENT
    ChatMessageStatus.DELIVERED,
    ChatMessageStatus.READ -> ChatMessage.Status.IS_READ
    ChatMessageStatus.FAILED -> ChatMessage.Status.DELIVERY_FAILED
}
