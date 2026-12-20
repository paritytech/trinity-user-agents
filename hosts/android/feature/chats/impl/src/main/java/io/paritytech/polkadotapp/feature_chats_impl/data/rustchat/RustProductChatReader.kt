package io.paritytech.polkadotapp.feature_chats_impl.data.rustchat

import io.parity.truapi.refusals
import io.parity.truapi.revisions
import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.MessageRevision
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductRoomRef
import io.paritytech.polkadotapp.feature_chats_api.domain.model.productIdFromChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.toProductRoomRef
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MessageNotSentError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MessageOutcomeUnknownError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MessageRefusedError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.QuotedMessageUnavailableError
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatFailedSend
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatMessagePage
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatMessageSearchHit
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatPagingState
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.LastMessageSummary
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.MessageEditHistoryItem
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ReplyQuotes
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.onEmpty
import kotlinx.coroutines.flow.retryWhen
import kotlinx.coroutines.withContext
import timber.log.Timber
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatStoreException
import uniffi.truapi.LegacyRoomOwnership
import uniffi.truapi.NativeChatMessage
import uniffi.truapi.NativeChatRefusal
import uniffi.truapi.NativeChatRefusedAction
import uniffi.truapi.NativeChatRoom
import uniffi.truapi.NativeChatSendRoute
import uniffi.truapi.NativeChatStore
import uniffi.truapi.NativeProductRoomActionOutcome
import uniffi.truapi.NativeProductRoomWindow
import uniffi.truapi.ProductId
import uniffi.truapi.chatRoomIconText
import javax.inject.Inject
import javax.inject.Singleton

/**
 * Reads and writes the product rooms the Rust chat store owns, for the host screens and rules.
 * Every call is one short store operation; no transaction stays open across calls.
 *
 * Message identity in the app is the product-visible message id (`message_id`), which is also
 * what replies quote and what renderers receive. Operations the store addresses by its stored id
 * translate through the room's messages.
 *
 * A room whose product keeps its messages stores none of them: its flows follow the window the core
 * holds while a screen shows the room, and the user's actions in it go to that window.
 */
@Singleton
class RustProductChatReader @Inject constructor(
    private val access: ProductChatStoreAccess,
) {
    private val productKept = ProductKeptRooms(access, CoroutineScope(SupervisorJob() + Dispatchers.Default))

    /**
     * The product room a chat id names when the Rust store serves it, or null for a contact chat, a
     * roomless extension chat, a non-product extension, or a legacy product room whose import failed
     * and stays in native storage.
     */
    suspend fun ref(chatId: ChatId): ProductRoomRef? {
        val candidate = chatId.toProductRoomRef() ?: return null
        access.awaitStore() ?: return candidate
        return ownedRef(candidate)
    }

    private fun ownedRef(candidate: ProductRoomRef): ProductRoomRef? =
        if (isReadOnly(candidate.productId, candidate.roomId)) null else candidate

    /** Whether the legacy product room stays in native storage, read-only. */
    fun isReadOnlyRoom(chatId: ChatId): Boolean {
        val candidate = chatId.toProductRoomRef() ?: return false
        return isReadOnly(candidate.productId, candidate.roomId)
    }

    private fun isReadOnly(productId: ProductId, roomId: String): Boolean = when (
        access.legacyRoomOwnership(productId, roomId)
    ) {
        LegacyRoomOwnership.BLOCKED,
        LegacyRoomOwnership.PENDING,
        -> true
        else -> false
    }

    suspend fun metadata(chatId: ChatId): RoomMetadata {
        val roomRef = ref(chatId) ?: return RoomMetadata(null, null)
        val store = access.awaitStore() ?: return RoomMetadata(null, null)
        val room = attempt("room") { store.room(roomRef.productId, roomRef.roomId) } ?: return RoomMetadata(null, null)
        return room.toMetadata()
    }

    fun metadataFlow(roomRef: ProductRoomRef): Flow<RoomMetadata> =
        observe(RoomMetadata(null, null)) { store ->
            store.room(roomRef.productId, roomRef.roomId)?.toMetadata() ?: RoomMetadata(null, null)
        }.distinctUntilChanged()

    fun roomExistsFlow(roomRef: ProductRoomRef): Flow<Boolean> =
        observe<Boolean?>(null) { store -> store.room(roomRef.productId, roomRef.roomId) != null }
            .filterNotNull()
            .distinctUntilChanged()

    fun messagesFlow(chatId: ChatId, roomRef: ProductRoomRef): Flow<List<ChatMessage>> =
        messagePageFlow(chatId, roomRef).map { it.messages }.distinctUntilChanged()

    fun messagePageFlow(chatId: ChatId, roomRef: ProductRoomRef): Flow<ChatMessagePage> =
        whereMessagesAre(
            roomRef,
            keptByProduct = { window -> window.toMessagePage(chatId, roomRef.extensionId) },
            stored = {
                observe(ChatMessagePage(emptyList(), isReady = false)) { store ->
                    val messages = allMessages(store, roomRef).map { message -> message.toChatMessage(chatId, roomRef.extensionId) }
                    ChatMessagePage(messages.asReversed(), isReady = true)
                }
            },
        )

    fun messageFlow(chatId: ChatId, roomRef: ProductRoomRef, messageId: ChatMessageId): Flow<ChatMessage?> =
        messagesFlow(chatId, roomRef)
            .map { messages -> messages.firstOrNull { it.id == messageId } }
            .distinctUntilChanged()

    fun revisionsFlow(chatId: ChatId, roomRef: ProductRoomRef): Flow<Map<ChatMessageId, MessageRevision>> =
        whereMessagesAre(
            roomRef,
            keptByProduct = { window -> window.toRevisions(chatId, roomRef.extensionId) },
            stored = {
                observe(emptyMap()) { store ->
                    allMessages(store, roomRef)
                        .filter { it.editedAt != null }
                        .associate { message ->
                            message.messageId to MessageRevision(
                                messageId = message.messageId,
                                content = message.toChatMessage(chatId, roomRef.extensionId).content,
                                chatId = chatId,
                                timestamp = message.editedAt?.toLong() ?: message.timestamp.toLong(),
                            )
                        }
                }
            },
        )

    fun reactionSummariesFlow(
        roomRef: ProductRoomRef,
    ): Flow<Map<ChatMessageId, List<ChatMessageUiModel.Reaction>>> =
        whereMessagesAre(
            roomRef,
            keptByProduct = { window -> window.toReactionSummaries() },
            stored = {
                observe(emptyMap()) { store ->
                    allMessages(store, roomRef)
                        .filter { it.reactions.isNotEmpty() }
                        .associate { message ->
                            message.messageId to message.reactions.map { summary ->
                                ChatMessageUiModel.Reaction(
                                    count = summary.count.toInt(),
                                    emoji = summary.emoji,
                                    reactedByUser = summary.reactedByUser,
                                )
                            }
                        }
                }
            },
        )

    /** The ends of the window of a room whose product keeps its messages; a room the store keeps is complete. */
    fun pagingFlow(roomRef: ProductRoomRef): Flow<ChatPagingState> =
        whereMessagesAre(
            roomRef,
            keptByProduct = { window -> window.toPaging() },
            stored = { flowOf(ChatPagingState.COMPLETE) },
        )

    /**
     * The messages of the user that cannot reach the product, by id, with what the user can do about each. The core
     * keeps them in the outbox of the signed-in account, whoever stores the room's messages.
     */
    fun failedSendsFlow(roomRef: ProductRoomRef): Flow<Map<ChatMessageId, ChatFailedSend>> =
        whereMessagesAre(
            roomRef,
            keptByProduct = { window -> window.toFailedSends() },
            stored = { observe(emptyMap()) { store -> allMessages(store, roomRef).toFailedSends() } },
        )

    /** Sends a message of the user that failed again under its id. False when its failure does not allow it. */
    suspend fun retryFailedSend(roomRef: ProductRoomRef, messageId: ChatMessageId): Boolean =
        attempt("retry") { requireStore().retryOutboxMessage(roomRef.productId, roomRef.roomId, messageId) } ?: false

    suspend fun sendFailedTextAgain(roomRef: ProductRoomRef, messageId: ChatMessageId): Boolean =
        attempt("send as new") { requireStore().resendStaleText(roomRef.productId, roomRef.roomId, messageId) } ?: false

    /** Drops a message of the user that failed. False when no failed message of the signed-in account is the one. */
    suspend fun discardFailedSend(roomRef: ProductRoomRef, messageId: ChatMessageId): Boolean =
        attempt("discard") { requireStore().discardOutboxMessage(roomRef.productId, roomRef.roomId, messageId) } ?: false

    /** What the replies of a room whose product keeps its messages quote outside the window; a room the store keeps has none. */
    fun replyQuotesFlow(chatId: ChatId, roomRef: ProductRoomRef): Flow<ReplyQuotes> =
        whereMessagesAre(
            roomRef,
            keptByProduct = { window -> window.toReplyQuotes(chatId, roomRef.extensionId) },
            stored = { flowOf(ReplyQuotes.NONE) },
        )

    fun summariesFlow(extensionIds: List<ChatExtensionId>): Flow<List<LastMessageSummary>> =
        observe(emptyList()) { store ->
            extensionIds.flatMap { extensionId ->
                val productId = productIdFromChatExtensionId(extensionId) ?: return@flatMap emptyList()
                store.listRooms(productId)
                    .filter { room -> !isReadOnly(productId, room.roomId) }
                    .map { room ->
                        room.toLastMessageSummary(ChatId.forExtensionRoom(extensionId, room.roomId), extensionId)
                    }
            }
        }.distinctUntilChanged()

    fun roomIdsFlow(extensionId: ChatExtensionId, productId: ProductId): Flow<List<ChatId>> =
        observe(emptyList()) { store ->
            store.listRooms(productId)
                .filter { room -> !isReadOnly(productId, room.roomId) }
                .map { room -> ChatId.forExtensionRoom(extensionId, room.roomId) }
        }.distinctUntilChanged()

    /** Each refusal of the product of the room from now on; nothing when the store is unavailable. */
    fun refusalsFlow(roomRef: ProductRoomRef): Flow<NativeChatRefusal> = merge(
        flow {
            val store = access.awaitStore() ?: return@flow
            emitAll(store.refusals(roomRef.productId, roomRef.roomId))
        },
        productKept.refusals(roomRef),
    )

    /**
     * Sends a text in a room whose product keeps its messages: true once the outbox kept it or the product took it,
     * false for a room whose messages the store keeps. A room no screen has open refuses the text. Throws
     * [MessageRefusedError] when the product did not take the text or never received it,
     * [QuotedMessageUnavailableError] when the quote is gone, and [MessageOutcomeUnknownError] when the host cannot
     * tell.
     */
    suspend fun sendToProductKeptRoom(roomRef: ProductRoomRef, text: String, replyTo: ChatMessageId?): Boolean {
        val outcome = productKept.send(roomRef, text, replyTo)
            ?: unopenedOutcome(roomRef, messageId = "", NativeChatRefusedAction.MESSAGE)
            ?: return false
        requireTaken(outcome)
        return true
    }

    /** False for a room whose messages the store keeps. Throws as [sendToProductKeptRoom] does. */
    suspend fun editInProductKeptRoom(roomRef: ProductRoomRef, messageId: ChatMessageId, text: String): Boolean {
        val outcome = productKept.edit(roomRef, messageId, text)
            ?: unopenedOutcome(roomRef, messageId, NativeChatRefusedAction.EDIT)
            ?: return false
        requireTaken(outcome)
        return true
    }

    /** Deletes a message of the user in a room whose product keeps its messages; false for a room the store keeps. */
    suspend fun deleteInProductKeptRoom(roomRef: ProductRoomRef, messageId: ChatMessageId): Boolean =
        productKept.delete(roomRef, messageId) || refusedUnopened(roomRef, messageId, NativeChatRefusedAction.DELETE)

    /** Whether the product of the room keeps its messages, as its configuration says now and from then on. */
    fun keptByProductFlow(roomRef: ProductRoomRef): Flow<Boolean> = productSourceFlow(roomRef)

    /** Toggles the user's reaction where the core applies the toggle. False for a room whose messages the store keeps. */
    suspend fun toggleProductKeptReaction(roomRef: ProductRoomRef, messageId: ChatMessageId, emoji: String): Boolean =
        productKept.toggleReaction(roomRef, messageId, emoji) ||
            refusedUnopened(roomRef, messageId, NativeChatRefusedAction.REACTION)

    suspend fun loadOlderMessages(roomRef: ProductRoomRef) = productKept.loadOlder(roomRef)

    suspend fun loadNewerMessages(roomRef: ProductRoomRef) = productKept.loadNewer(roomRef)

    /** Replaces the window with the newest page of the room. */
    fun showNewestMessages(roomRef: ProductRoomRef) = productKept.reload(roomRef)

    /** Pages until the window holds the message. False for a room that does not page, or that has no such message. */
    suspend fun jumpToMessage(roomRef: ProductRoomRef, messageId: ChatMessageId): Boolean =
        productKept.jumpTo(roomRef, messageId)

    fun placeholderFlow(roomRef: ProductRoomRef): Flow<String?> =
        metadataFlow(roomRef).map { it.placeholder }.distinctUntilChanged()

    suspend fun roomIds(extensionId: ChatExtensionId, productId: ProductId): List<ChatId> {
        val store = access.awaitStore() ?: return emptyList()
        val rooms = store.listRooms(productId)
        return rooms
            .filter { room -> !isReadOnly(productId, room.roomId) }
            .map { room -> ChatId.forExtensionRoom(extensionId, room.roomId) }
    }

    suspend fun deleteRoom(roomRef: ProductRoomRef): Boolean {
        val store = requireStore()
        return store.deleteRoom(roomRef.productId, roomRef.roomId)
    }

    suspend fun persistedMessages(chatId: ChatId, roomRef: ProductRoomRef): List<ChatMessage> {
        val store = access.awaitStore() ?: return emptyList()
        return allMessages(store, roomRef).map { message -> message.toChatMessage(chatId, roomRef.extensionId) }
    }

    suspend fun messageById(chatId: ChatId, roomRef: ProductRoomRef, messageId: ChatMessageId): ChatMessage? {
        val store = access.awaitStore() ?: return null
        return allMessages(store, roomRef)
            .firstOrNull { it.messageId == messageId }
            ?.toChatMessage(chatId, roomRef.extensionId)
    }

    /**
     * Stores a message the user wrote and answers it as stored, with who tells the product of it. Text
     * posts only; a reply id is the app message id and is translated to the store's stored id. Throws
     * [QuotedMessageUnavailableError] when the product deleted the quoted message, and [MessageNotSentError]
     * when the write never started or the store refused it before writing; both store nothing.
     */
    suspend fun appendUserMessage(
        chatId: ChatId,
        roomRef: ProductRoomRef,
        message: ChatMessage,
        onCommitted: (SavedUserMessage) -> Unit = {},
    ): SavedUserMessage {
        val store = requireStoreForUserWrite()
        val body = message.content.toRustBody()
        val replyTo = message.replyToMessageId?.let { requireQuotedStoredId(store, roomRef, it) }
        currentCoroutineContext().ensureActive()
        // SQLite can commit after UniFFI drops a cancelled future. Keep the result through the product handoff.
        return withContext(NonCancellable) {
            val stored = try {
                store.appendUserMessage(
                    productId = roomRef.productId,
                    roomId = roomRef.roomId,
                    messageId = message.id,
                    body = body,
                    replyTo = replyTo,
                    timestamp = message.timestamp.takeIf { it > 0 }?.toULong(),
                )
            } catch (error: ChatStoreException) {
                throw when {
                    error !is ChatStoreException.UnknownMessage -> error.asNotSentIfRefusedBeforeWrite()
                    replyTo == null -> error
                    else -> QuotedMessageUnavailableError()
                }
            }
            SavedUserMessage(
                message = stored.message.toChatMessage(chatId, roomRef.extensionId),
                hostPostsToProduct = stored.route == NativeChatSendRoute.MESSAGE_POSTED,
            ).also(onCommitted)
        }
    }

    suspend fun markSeenForMessageIds(roomRef: ProductRoomRef, messageIds: List<ChatMessageId>) {
        if (messageIds.isEmpty()) return
        if (productKept.markSeen(roomRef, messageIds)) return
        val store = access.awaitStore() ?: return
        attempt("mark visible messages seen") {
            store.markMessagesSeen(roomRef.productId, roomRef.roomId, messageIds, messageIds)
        }
    }

    suspend fun markHiddenSeen(roomRef: ProductRoomRef) {
        val store = access.awaitStore() ?: return
        attempt("mark hidden items seen") {
            val messages = allMessages(store, roomRef)
            val hidden = messages.filter { it.body is ChatMessageBody.Event && it.unread }.map { it.messageId }
            val reactions = messages.filter { row -> row.reactions.any { it.unseen } }.map { it.messageId }
            if (hidden.isNotEmpty() || reactions.isNotEmpty()) {
                store.markMessagesSeen(roomRef.productId, roomRef.roomId, hidden, reactions)
            }
        }
    }

    suspend fun placeUserReaction(roomRef: ProductRoomRef, messageId: ChatMessageId, emoji: String) {
        val store = requireStore()
        store.placeUserReaction(roomRef.productId, roomRef.roomId, messageId, emoji)
    }

    suspend fun removeUserReaction(roomRef: ProductRoomRef, messageId: ChatMessageId, emoji: String) {
        val store = requireStore()
        store.removeUserReaction(roomRef.productId, roomRef.roomId, messageId, emoji)
    }

    /** Throws [MessageNotSentError] when the edit never started or the store refused it before writing. */
    suspend fun editUserMessage(chatId: ChatId, roomRef: ProductRoomRef, messageId: ChatMessageId, newText: String): ChatMessage {
        val store = requireStoreForUserWrite()
        val stored = try {
            store.editUserMessage(
                productId = roomRef.productId,
                roomId = roomRef.roomId,
                messageId = messageId,
                text = newText,
                editedAt = System.currentTimeMillis().toULong(),
            )
        } catch (error: ChatStoreException) {
            throw error.asNotSentIfRefusedBeforeWrite()
        }
        return stored.toChatMessage(chatId, roomRef.extensionId)
    }

    suspend fun editHistory(chatId: ChatId, roomRef: ProductRoomRef, messageId: ChatMessageId): List<MessageEditHistoryItem> {
        val store = access.awaitStore() ?: return emptyList()
        val message = allMessages(store, roomRef)
            .firstOrNull { it.messageId == messageId }
            ?: return emptyList()
        val currentText = message.body.plainText() ?: return emptyList()
        val previous = message.revision?.let { revision ->
            revision.body.plainText()?.let { text ->
                MessageEditHistoryItem(
                    text = text,
                    timestamp = revision.editedAt?.toLong() ?: message.timestamp.toLong(),
                )
            }
        }
        val current = MessageEditHistoryItem(
            text = currentText,
            timestamp = message.editedAt?.toLong() ?: message.timestamp.toLong(),
        )
        return listOfNotNull(previous, current)
    }

    /**
     * Searches the candidate rooms by asking the store per product. Each hit carries its room, so
     * it is attributed directly; hits of rooms outside the candidates are dropped.
     */
    suspend fun searchHits(query: String, candidateChatIds: List<ChatId>): List<ChatMessageSearchHit> {
        if (candidateChatIds.isEmpty()) return emptyList()
        val store = access.awaitStore() ?: return emptyList()
        val candidates = candidateChatIds.mapNotNull { chatId ->
            val candidate = chatId.toProductRoomRef() ?: return@mapNotNull null
            ownedRef(candidate)?.let { it to chatId }
        }
        if (candidates.isEmpty()) return emptyList()
        val candidateChatIdsSet = candidates.map { it.second }.toSet()
        val chatIdByRoom = candidates.associate { (roomRef, chatId) -> (roomRef.productId.value to roomRef.roomId) to chatId }
        val refByProduct = candidates.associate { (roomRef, _) -> roomRef.productId.value to roomRef }

        val hits = mutableListOf<ChatMessageSearchHit>()
        for ((productKey, roomRef) in refByProduct) {
            val messages = attempt("search") { store.searchMessages(roomRef.productId, query, SEARCH_LIMIT) } ?: continue
            for (message in messages) {
                val chatId = chatIdByRoom[productKey to message.roomId] ?: continue
                if (chatId !in candidateChatIdsSet) continue
                hits += ChatMessageSearchHit(
                    chatId = chatId,
                    messageId = message.messageId,
                    snippet = message.body.searchableText(),
                    timestamp = message.timestamp.toLong(),
                )
            }
        }
        return hits
    }

    /**
     * [keptByProduct] of the window a screen shows while the product of the room keeps its messages, else [stored]. A
     * room that moves its messages either way changes source at once.
     */
    private fun <T> whereMessagesAre(
        roomRef: ProductRoomRef,
        keptByProduct: (NativeProductRoomWindow) -> T,
        stored: () -> Flow<T>,
    ): Flow<T> = productSourceFlow(roomRef)
        .flatMapLatest { productKeeps ->
            if (productKeeps) {
                productKept.windows(roomRef).map { window -> keptByProduct(window) }
            } else {
                stored()
            }
        }
        .distinctUntilChanged()

    /**
     * True when the product of the room keeps its messages, after telling the user it did not take [action]: no screen
     * had the room open, as while it opens. The store refuses the user's writes for such a room.
     */
    private suspend fun refusedUnopened(roomRef: ProductRoomRef, messageId: ChatMessageId, action: NativeChatRefusedAction): Boolean {
        val store = access.awaitStore() ?: return false
        val keptByProduct = attempt("room") { store.room(roomRef.productId, roomRef.roomId) }?.config?.productSource == true
        if (keptByProduct) productKept.refuseUnopened(roomRef, messageId, action)
        return keptByProduct
    }

    /** The refusal [refusedUnopened] reported, or null for a room whose messages the store keeps. */
    private suspend fun unopenedOutcome(
        roomRef: ProductRoomRef,
        messageId: ChatMessageId,
        action: NativeChatRefusedAction,
    ): NativeProductRoomActionOutcome? =
        NativeProductRoomActionOutcome.Refused(reason = null).takeIf { refusedUnopened(roomRef, messageId, action) }

    // A refusal already reached the screen as a notice, so its error carries none. An unknown outcome may have
    // reached the product, so it is not a refusal.
    private fun requireTaken(outcome: NativeProductRoomActionOutcome) {
        throw when (outcome) {
            is NativeProductRoomActionOutcome.Done -> return
            is NativeProductRoomActionOutcome.Refused -> MessageRefusedError()
            is NativeProductRoomActionOutcome.QuoteUnavailable -> QuotedMessageUnavailableError()
            is NativeProductRoomActionOutcome.Unknown -> MessageOutcomeUnknownError()
        }
    }

    private fun productSourceFlow(roomRef: ProductRoomRef): Flow<Boolean> =
        observe(false) { store -> store.room(roomRef.productId, roomRef.roomId)?.config?.productSource == true }
            .distinctUntilChanged()

    private suspend fun requireStore(): NativeChatStore =
        access.awaitStore() ?: throw IllegalStateException("The Rust chat store is unavailable")

    private suspend fun requireStoreForUserWrite(): NativeChatStore =
        access.awaitStore() ?: throw MessageNotSentError(IllegalStateException("The Rust chat store is unavailable"))

    // The store checks the route and loads the room before it writes, and rolls back on either failure.
    // Other failures, such as a database error, can follow a commit and stay as they are.
    private fun ChatStoreException.asNotSentIfRefusedBeforeWrite(): Throwable = when (this) {
        is ChatStoreException.NotConfigured,
        is ChatStoreException.UnknownRoom,
        is ChatStoreException.ProductStoredRoom,
        -> MessageNotSentError(this)
        else -> this
    }

    private suspend fun requireQuotedStoredId(store: NativeChatStore, roomRef: ProductRoomRef, messageId: ChatMessageId): String =
        allMessages(store, roomRef).firstOrNull { it.messageId == messageId }?.storedId
            ?: throw QuotedMessageUnavailableError()

    private suspend fun allMessages(store: NativeChatStore, roomRef: ProductRoomRef): List<NativeChatMessage> {
        val messages = mutableListOf<NativeChatMessage>()
        var afterOrder: Long? = null
        while (true) {
            val page = store.messages(roomRef.productId, roomRef.roomId, afterOrder, PAGE_SIZE)
            if (page.isEmpty()) break
            messages += page
            val lastOrder = page.last().order
            if (page.size < PAGE_SIZE.toInt() || lastOrder == afterOrder) break
            afterOrder = lastOrder
        }
        return messages
    }

    private fun <T> observe(default: T, read: suspend (NativeChatStore) -> T): Flow<T> = flow {
        val store = access.awaitStore()
        if (store == null) {
            emit(default)
            return@flow
        }
        var failures = 0
        var initial = true
        emitAll(
            store.revisions()
                .map { read(store).also { failures = 0; initial = false } }
                .retryWhen { error, _ ->
                    if (error !is ChatStoreException.Database || failures >= 3) return@retryWhen false
                    if (initial) {
                        emit(default)
                        initial = false
                    }
                    delay(100L shl failures++)
                    true
                }
                .catch { error ->
                    if (error is CancellationException) throw error
                    Timber.w(error, "Rust chat revision stream failed")
                }
                .onEmpty { emit(default) }
        )
    }

    private suspend fun <T> attempt(label: String, block: suspend () -> T): T? = try {
        block()
    } catch (error: CancellationException) {
        throw error
    } catch (error: Exception) {
        Timber.w(error, "Rust chat store %s failed", label)
        null
    }

    private fun NativeChatRoom.toMetadata(): RoomMetadata = RoomMetadata(
        name = name,
        icon = roomIconText(icon),
        description = description,
        placeholder = placeholder,
    )

    private fun NativeChatRoom.toLastMessageSummary(chatId: ChatId, extensionId: ChatExtensionId): LastMessageSummary {
        val last = lastMessage?.toChatMessage(chatId, extensionId)
        return LastMessageSummary(
            chatId = chatId,
            lastMessage = last,
            // The store's own order sequence is not comparable with the native chat store's.
            lastMessageSortOrder = null,
            unseenCount = unseenCount.toInt(),
            hasUnseenReaction = unseenReaction,
            chatCreatedAt = createdAt.toLong(),
            roomMetadata = toMetadata(),
            storedConfig = storedConfig,
            storedPreview = storedPreview,
            fromProductStore = true,
        )
    }

    private fun ChatMessage.Content.toRustBody(): ChatMessageBody = when (this) {
        is ChatMessage.Content.Text -> ChatMessageBody.Text(text)
        is ChatMessage.Content.RichText -> {
            require(attachments.isEmpty()) { "Attachments are not supported in product rooms" }
            ChatMessageBody.Text(text.orEmpty())
        }
        else -> throw IllegalArgumentException("Product rooms accept text posts only")
    }

    private fun ChatMessageBody.plainText(): String? = when (this) {
        is ChatMessageBody.Text -> text
        is ChatMessageBody.RichText -> text
        else -> null
    }

    private fun ChatMessageBody.searchableText(): String = when (this) {
        is ChatMessageBody.Text -> text
        is ChatMessageBody.RichText -> previewText().orEmpty()
        is ChatMessageBody.Custom -> alt.orEmpty()
        else -> ""
    }

    private fun roomIconText(icon: uniffi.truapi.ImageSource?): String? =
        chatRoomIconText(icon).takeIf { it.isNotEmpty() }

    private companion object {
        val PAGE_SIZE = 500u
        val SEARCH_LIMIT = 50u
    }
}

data class SavedUserMessage(val message: ChatMessage, val hostPostsToProduct: Boolean)
