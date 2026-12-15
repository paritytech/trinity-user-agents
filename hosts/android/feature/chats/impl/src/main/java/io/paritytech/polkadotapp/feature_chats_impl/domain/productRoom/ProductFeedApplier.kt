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
import io.paritytech.polkadotapp.feature_chats_impl.data.declarations.ChatRoomDeclarationsWriter
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRoomRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.CustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.MessageRevisionRepository
import timber.log.Timber
import uniffi.truapi.ChatFeedDecision
import uniffi.truapi.ChatFeedFacts
import uniffi.truapi.PreparedChatFeedUpdate
import uniffi.truapi.ChatFeedOutcome
import uniffi.truapi.ChatFeedWrite
import uniffi.truapi.ChatMessageAuthor
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatStoredMessage
import uniffi.truapi.ChatStoredMessageIds
import uniffi.truapi.chatFeedDecision
import javax.inject.Inject

/**
 * Applies the feed updates that an extension pushes to one of its rooms (Chat Extension v2, `update_feed`). The core's
 * chat room rules decide each update from the facts that this class reads; the read, the decision and the write run in
 * one database transaction, so a refused or failed update leaves the room as it was.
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
    /**
     * [store] writes a new message the way the chat engine stores every message, in the transaction, and tells whether
     * it stored it. [announce] tells the rest of the app about a stored message once the transaction committed, so a
     * rolled-back update announces nothing.
     */
    @Suppress("LongParameterList")
    suspend fun apply(
        extensionId: ChatExtensionId,
        chatId: ChatId,
        prepared: PreparedChatFeedUpdate,
        persist: Boolean,
        update: ProductFeedUpdateModel,
        decoder: CustomContentDecoder,
        store: suspend (ChatMessage) -> Boolean,
        announce: (ChatMessage) -> Unit,
    ): Result<ChatFeedOutcome> = runCancellableCatching {
        val stored = mutableListOf<ChatMessage>()
        val save: suspend (ChatMessage) -> Unit = { message -> if (store(message)) stored += message }
        val decision = declarationsWriter.withTransaction {
            val facts = readFacts(extensionId, chatId, prepared, persist, decoder)
            chatFeedDecision(prepared, facts).also { decision ->
                if (decision is ChatFeedDecision.Apply) write(decision.write, extensionId, chatId, update, decoder, save)
            }
        }

        stored.forEach(announce)
        when (decision) {
            is ChatFeedDecision.Refuse -> ChatFeedOutcome.Refused(decision.error)
            is ChatFeedDecision.Apply -> {
                if (decision.write is ChatFeedWrite.ShowOnly && !feedListeners.deliver(chatId, update)) {
                    Timber.d("truapi.chat.updateFeed: no open room shows the update")
                }
                ChatFeedOutcome.Applied
            }
        }
    }

    private suspend fun readFacts(
        extensionId: ChatExtensionId,
        chatId: ChatId,
        prepared: PreparedChatFeedUpdate,
        persist: Boolean,
        decoder: CustomContentDecoder,
    ): ChatFeedFacts {
        val roomExists = chatId.isExtensionChat(extensionId) && chatRoomRepository.roomExists(chatId)
        if (!roomExists || !persist) return ChatFeedFacts(persist = persist, roomExists = roomExists, target = null, replyTargetId = null)

        return ChatFeedFacts(
            persist = true,
            roomExists = true,
            target = find(chatId, extensionId, prepared.target, decoder),
            replyTargetId = prepared.replyTo?.let { find(chatId, extensionId, it, decoder)?.storedId },
        )
    }

    // A product id names a message of this room only, whatever the store holds under the same id elsewhere. The id of
    // a pushed message comes before the bare id.
    private suspend fun find(
        chatId: ChatId,
        extensionId: ChatExtensionId,
        ids: ChatStoredMessageIds,
        decoder: CustomContentDecoder,
    ): ChatStoredMessage? = listOf(ids.pushedId, ids.bareId)
        .firstNotNullOfOrNull { candidate -> chatMessageRepository.getMessageById(chatId, candidate, decoder)?.takeIf { it.chatId == chatId } }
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
