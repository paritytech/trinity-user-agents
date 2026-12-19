package io.paritytech.polkadotapp.feature_chats_impl.domain.interactors

import android.net.Uri
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.Timestamp
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.common.utils.flowOfAll
import io.paritytech.polkadotapp.common.utils.inBackground
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.mapError
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.database.model.ChatMessageLocal
import io.paritytech.polkadotapp.feature_calls_api.domain.CallController
import io.paritytech.polkadotapp.feature_calls_api.domain.CallStateTracker
import io.paritytech.polkadotapp.feature_chats_api.domain.ContactChatSessionManager
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.AddContactUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatFooterRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatHeaderRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatMenuRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatMessageRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatConfig
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage.Content.CoinagePayment
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageReaction
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageReactionContent
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatVariant
import io.paritytech.polkadotapp.feature_chats_api.domain.model.MessageRevision
import io.paritytech.polkadotapp.feature_chats_api.domain.model.OpenChatRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.model.contactOrNull
import io.paritytech.polkadotapp.feature_chats_api.domain.model.onContact
import io.paritytech.polkadotapp.feature_chats_api.domain.model.paymentContentOrNull
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.CustomChatAppearance
import io.paritytech.polkadotapp.feature_chats_impl.data.notifications.ChatNotificationPublisher
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatDraftRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatSeenRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactsRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.getContactResult
import io.paritytech.polkadotapp.feature_chats_impl.data.rustchat.RustProductChatReader
import io.paritytech.polkadotapp.feature_chats_impl.data.storage.AttachmentFileStorage
import io.paritytech.polkadotapp.feature_chats_impl.data.storage.FileTooLargeException
import io.paritytech.polkadotapp.feature_chats_impl.data.storage.MAX_ATTACHMENT_SIZE
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatActiveTrackerInternal
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatEngine
import io.paritytech.polkadotapp.feature_chats_impl.domain.chatDisplay.ChatDisplayGenerator
import io.paritytech.polkadotapp.feature_chats_impl.domain.chatRequest.IncomingChatRequestProcessor
import io.paritytech.polkadotapp.feature_chats_impl.domain.chatRequest.cancel.OutgoingChatRequestCanceller
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.ChatRequestError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.LeftChatNotSentError
import io.paritytech.polkadotapp.feature_chats_impl.domain.extension.accountIdsByCoinKey
import io.paritytech.polkadotapp.feature_chats_impl.domain.extension.reclaimGroupOf
import io.paritytech.polkadotapp.feature_chats_impl.domain.identitySigning.IdentitySigningConsent
import io.paritytech.polkadotapp.feature_chats_impl.domain.identitySigning.IdentitySigningConsentUseCase
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatDisplay
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatFailedSend
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatMessagePage
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatPagingState
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.InitiateCallResult
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.MessageEditHistoryItem
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ReplyQuotes
import io.paritytech.polkadotapp.feature_chats_impl.domain.originDisplay.MessageOriginDisplayResolver
import io.paritytech.polkadotapp.feature_chats_impl.domain.originDisplay.MessageOriginDisplayResolverProvider
import io.paritytech.polkadotapp.feature_chats_impl.domain.sessions.signer.ContactChatSigners
import io.paritytech.polkadotapp.feature_chats_impl.domain.usecase.DeleteLocalChatUseCase
import io.paritytech.polkadotapp.feature_chats_impl.domain.usecase.SendAttachmentMessageUseCase
import io.paritytech.polkadotapp.feature_chats_impl.domain.usecase.SubscribeUserInputStateUseCase
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.ReclaimHandedOffCoinsUseCase
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.truapi.NativeChatRefusal
import javax.inject.Inject
import kotlin.time.Duration.Companion.seconds
import kotlin.time.ExperimentalTime
import kotlinx.coroutines.flow.flowOf as flowOfValue

class ChatFeedInteractor @Inject internal constructor(
    private val chatMessageRepository: ChatMessageRepository,
    private val chatDraftRepository: ChatDraftRepository,
    private val chatSessionManager: ContactChatSessionManager,
    private val chatNotificationPublisher: ChatNotificationPublisher,
    private val chatActiveTracker: ChatActiveTrackerInternal,
    private val chatEngine: ChatEngine,
    private val productRooms: RustProductChatReader,
    private val contactsRepository: ContactsRepository,
    private val coroutineDispatchers: CoroutineDispatchers,
    private val chatDisplayGenerator: ChatDisplayGenerator,
    private val messageOriginDisplayResolverProvider: MessageOriginDisplayResolverProvider,
    private val addContactUseCase: AddContactUseCase,
    private val deleteLocalChat: DeleteLocalChatUseCase,
    private val incomingChatRequestProcessor: IncomingChatRequestProcessor,
    private val callController: CallController,
    private val callStateTracker: CallStateTracker,
    private val attachmentFileStorage: AttachmentFileStorage,
    private val reclaimHandedOffCoinsUseCase: ReclaimHandedOffCoinsUseCase,
    private val chatSigners: ContactChatSigners,
    private val identitySigningConsent: IdentitySigningConsentUseCase,
    private val chatSeenRepository: ChatSeenRepository,
    private val outgoingChatRequestCanceller: OutgoingChatRequestCanceller,
    private val subscribeUserInputStateUseCase: SubscribeUserInputStateUseCase,
    private val sendAttachmentMessageUseCase: SendAttachmentMessageUseCase,
) {
    fun initiateCall(chatId: ChatId, callerName: String, withVideo: Boolean): InitiateCallResult {
        val activeCall = callStateTracker.getActiveCall()

        return when {
            activeCall == null -> {
                callController.initiateCall(chatId, callerName, withVideo)
                InitiateCallResult.DONE
            }

            activeCall.chatId == chatId -> {
                callController.openOngoingCallScreen()
                InitiateCallResult.DONE
            }

            else -> InitiateCallResult.BUSY_IN_ANOTHER_CHAT
        }
    }

    fun subscribeUserInputState(request: OpenChatRequest): Flow<ChatUserInputState> = subscribeUserInputStateUseCase(request)

    fun observeChatDisplay(request: OpenChatRequest): Flow<Result<ChatDisplay>> {
        return when (request) {
            is OpenChatRequest.ExistingChat -> chatEngine.observeChatDisplay(request.chatId)
            is OpenChatRequest.StartChatWithContact -> flowOf { Result.success(getChatDisplay(request)) }
        }.inBackground()
    }

    suspend fun getHeaderRendererForChat(chatId: ChatId): CustomChatHeaderRenderer? =
        chatEngine.getHeaderRendererForChat(chatId)

    fun subscribeChatReactions(chatId: ChatId): Flow<Map<ChatMessageId, List<ChatMessageReaction>>> {
        return chatEngine.subscribeReactions(chatId)
    }

    fun subscribeChatReactionSummaries(chatId: ChatId): Flow<Map<ChatMessageId, List<ChatMessageUiModel.Reaction>>> {
        return chatEngine.subscribeReactionSummaries(chatId)
    }

    suspend fun getMessageOriginDisplayResolver(request: OpenChatRequest): MessageOriginDisplayResolver {
        return messageOriginDisplayResolverProvider.getResolver(request)
    }

    suspend fun addUserReaction(chatId: ChatId, messageId: ChatMessageId, content: ChatMessageReactionContent) {
        if (chatEngine.placeRustUserReaction(chatId, messageId, content.emoji)) return
        val reaction = ChatMessageReaction(
            messageId = messageId,
            content = content,
            origin = ChatMessageOrigin.User,
            timestamp = System.currentTimeMillis()
        )

        chatMessageRepository.addReaction(reaction, chatId)
        chatEngine.sendUserMessage(
            chatId = chatId,
            content = ChatMessage.Content.Reacted(messageId, content)
        )
    }

    suspend fun removeUserReaction(chatId: ChatId, messageId: ChatMessageId, content: ChatMessageReactionContent) {
        if (chatEngine.removeRustUserReaction(chatId, messageId, content.emoji)) return
        val reaction = ChatMessageReaction(
            messageId = messageId,
            content = content,
            origin = ChatMessageOrigin.User,
            timestamp = System.currentTimeMillis()
        )
        chatMessageRepository.removeMessageReaction(reaction, chatId)
        chatEngine.sendUserMessage(
            chatId = chatId,
            content = ChatMessage.Content.ReactionRemoved(messageId, content)
        )
    }

    fun subscribeMessages(chatId: ChatId): Flow<ChatMessagePage> = flowOfAll {
        productRooms.ref(chatId)?.let { productRooms.messagePageFlow(chatId, it) }
            ?: chatEngine.subscribeMessagesFeed(chatId).map { ChatMessagePage(it, isReady = true) }
    }.inBackground()

    fun subscribePaging(chatId: ChatId): Flow<ChatPagingState> = flowOfAll {
        productRooms.ref(chatId)?.let { productRooms.pagingFlow(it) } ?: flowOfValue(ChatPagingState.COMPLETE)
    }.inBackground()

    fun subscribeReplyQuotes(chatId: ChatId): Flow<ReplyQuotes> = flowOfAll {
        productRooms.ref(chatId)?.let { productRooms.replyQuotesFlow(chatId, it) } ?: flowOfValue(ReplyQuotes.NONE)
    }.inBackground()

    suspend fun loadOlderMessages(chatId: ChatId) {
        productRooms.ref(chatId)?.let { productRooms.loadOlderMessages(it) }
    }

    suspend fun loadNewerMessages(chatId: ChatId) {
        productRooms.ref(chatId)?.let { productRooms.loadNewerMessages(it) }
    }

    /** Replaces the window of a room whose product keeps its messages with its newest page. */
    suspend fun showNewestMessages(chatId: ChatId) {
        productRooms.ref(chatId)?.let { productRooms.showNewestMessages(it) }
    }

    /** Pages until the window holds the message. False for a chat that does not page, or that has no such message. */
    suspend fun jumpToMessage(chatId: ChatId, messageId: ChatMessageId): Boolean =
        productRooms.ref(chatId)?.let { productRooms.jumpToMessage(it, messageId) } ?: false

    fun subscribeKeptByProduct(chatId: ChatId): Flow<Boolean> = flowOfAll {
        productRooms.ref(chatId)?.let { productRooms.keptByProductFlow(it) } ?: flowOfValue(false)
    }.inBackground()

    suspend fun deleteProductKeptMessage(chatId: ChatId, messageId: ChatMessageId) {
        productRooms.ref(chatId)?.let { productRooms.deleteInProductKeptRoom(it, messageId) }
    }

    /** False for a chat whose reactions the caller changes itself with [addUserReaction] and [removeUserReaction]. */
    suspend fun toggleProductKeptReaction(chatId: ChatId, messageId: ChatMessageId, emoji: String): Boolean =
        productRooms.ref(chatId)?.let { productRooms.toggleProductKeptReaction(it, messageId, emoji) } ?: false

    /** The messages of the user that cannot reach the product, with what the user can do about each. */
    fun subscribeFailedSends(chatId: ChatId): Flow<Map<ChatMessageId, ChatFailedSend>> = flowOfAll {
        productRooms.ref(chatId)?.let { productRooms.failedSendsFlow(it) } ?: flowOfValue(emptyMap())
    }.inBackground()

    suspend fun retryFailedSend(chatId: ChatId, messageId: ChatMessageId): Boolean =
        productRooms.ref(chatId)?.let { productRooms.retryFailedSend(it, messageId) } ?: false

    suspend fun sendFailedTextAgain(chatId: ChatId, messageId: ChatMessageId): Boolean =
        productRooms.ref(chatId)?.let { productRooms.sendFailedTextAgain(it, messageId) } ?: false

    suspend fun discardFailedSend(chatId: ChatId, messageId: ChatMessageId): Boolean =
        productRooms.ref(chatId)?.let { productRooms.discardFailedSend(it, messageId) } ?: false

    fun subscribePeerSeenOrder(chatId: ChatId): Flow<Long> {
        return when (chatId.chatVariant()) {
            is ChatVariant.Extension -> flowOfValue(Long.MAX_VALUE)
            is ChatVariant.Contact -> chatSeenRepository.subscribePeerSeenOrder(chatId).inBackground()
        }
    }

    suspend fun sendTextMessage(
        chatId: ChatId,
        text: String,
        replyToMessageId: ChatMessageId?
    ) {
        identitySigningConsent.reopenIfDeclined(chatId)

        val content = ChatMessage.Content.Text(text)
        chatEngine.sendUserMessage(
            chatId = chatId,
            content = content,
            replyToMessageId = replyToMessageId
        )
    }

    suspend fun sendAttachmentMessage(
        chatId: ChatId,
        contentUri: Uri,
        mimeType: String,
        fileSize: InformationSize,
        text: String?,
        replyToMessageId: ChatMessageId?
    ): Result<Unit> = runCancellableCatching {
        if (fileSize > MAX_ATTACHMENT_SIZE) {
            throw FileTooLargeException(fileSize, MAX_ATTACHMENT_SIZE)
        }

        // we have to make a copy since this uri will become unavailable once user closes the app
        // this process is quick, so we can do that right when we received original uri
        attachmentFileStorage.copyToLocalStorage(contentUri, mimeType)
    }.flatMap { localUri ->
        sendAttachmentMessageUseCase(
            chatId = chatId,
            localUri = localUri,
            mimeType = mimeType,
            fileSize = fileSize,
            text = text,
            replyToMessageId = replyToMessageId,
        )
    }

    suspend fun sendContactRequest(
        request: OpenChatRequest.StartChatWithContact,
        welcomeMessage: String,
    ): Result<Unit> {
        return with(request) {
            addContactUseCase.addContactWithChatRequest(
                contactAccountId = contactAccountId,
                username = username,
                avatar = avatar,
                chatKey = chatKey,
                sharedSecretDerivationDomain = sharedSecretDerivationDomain,
                ourMetaAccountId = ourMetaAccountId,
                origin = origin,
                welcomeMessage = ChatMessage.Content.RichText(welcomeMessage, emptyList())
            )
        }
    }

    suspend fun markVisibleProductMessage(chatId: ChatId, messageId: ChatMessageId): Boolean {
        if (!chatEngine.markVisibleProductMessage(chatId, messageId)) return false
        chatNotificationPublisher.cancelChatNotification(chatId)
        return true
    }

    suspend fun markMessagesAsReadUpToTimestamp(chatId: ChatId, timestamp: Timestamp) {
        chatMessageRepository.markMessagesAsReadUpToTimestamp(chatId, timestamp)
        chatNotificationPublisher.cancelChatNotification(chatId)
    }

    // Workaround: messages like reactions and edits exist in DB but not in UI models,
    // causing the unread counter to be wrong. Mark them as read directly.
    suspend fun markNonDisplayableMessagesAsRead(chatId: ChatId) {
        val nonDisplayableTypes = listOf(
            ChatMessageLocal.Type.REACTED,
            ChatMessageLocal.Type.REACTION_REMOVED,
            ChatMessageLocal.Type.EDITED,
            ChatMessageLocal.Type.LEFT_CHAT,
        ).map { it.name }
        chatMessageRepository.markMessagesByTypesAsRead(chatId, nonDisplayableTypes)
    }

    suspend fun markMessagesAsRead(messageIds: List<ChatMessageId>) {
        chatMessageRepository.updateMessagesStatus(messageIds, ChatMessage.Status.IS_READ)
    }

    fun setChatActive(chatId: ChatId) {
        chatActiveTracker.setActive(chatId)
        chatNotificationPublisher.cancelChatNotification(chatId)
    }

    fun setChatInactive() {
        chatActiveTracker.clear()
    }

    fun getChatConfig(chatRequest: OpenChatRequest): Flow<ChatConfig> {
        return when (chatRequest) {
            is OpenChatRequest.ExistingChat -> chatEngine.getChatConfig(chatRequest.chatId)
            is OpenChatRequest.StartChatWithContact -> flowOfValue(ChatConfig.Default)
        }
    }

    suspend fun getFooterRendererForChat(chatId: ChatId): CustomChatFooterRenderer? =
        chatEngine.getFooterRendererForChat(chatId)

    suspend fun getMenuRendererForChat(chatId: ChatId): CustomChatMenuRenderer? =
        chatEngine.getMenuRendererForChat(chatId)

    suspend fun getCustomAppearanceForChat(chatId: ChatId): CustomChatAppearance? =
        chatEngine.getCustomAppearanceForChat(chatId)

    suspend fun animatesMessageReveal(chatId: ChatId): Boolean =
        chatEngine.animatesMessageReveal(chatId)

    suspend fun getLastRevealedTimestamp(chatId: ChatId): Timestamp? =
        chatEngine.getLastRevealedTimestamp(chatId)

    suspend fun setLastRevealedTimestamp(chatId: ChatId, timestamp: Timestamp) =
        chatEngine.setLastRevealedTimestamp(chatId, timestamp)

    suspend fun getCustomMessageRenderersForChat(chatId: ChatId): Map<String, CustomChatMessageRenderer<*>> =
        chatEngine.getCustomRenderersForChat(chatId)

    // A blocked chat signs nothing, and after unblocking it asks again before signing with the identity account.
    suspend fun blockUser(chatId: ChatId): Result<Unit> = runCatching {
        chatId.onContact { contactChat ->
            contactsRepository.withTransaction {
                contactsRepository.setBlocked(contactChat.contactAccountId, true)
                identitySigningConsent.revoke(contactChat.contactAccountId)
            }
            releaseChatSigner(contactChat.contactAccountId)
        }
    }

    suspend fun unblockUser(chatId: ChatId): Result<Unit> = runCatching {
        chatId.onContact { contactChat ->
            contactsRepository.setBlocked(contactChat.contactAccountId, false)
        }
    }

    suspend fun leaveChat(chatId: ChatId): Result<Unit> {
        if (chatEngine.isReadOnlyRoom(chatId)) {
            return Result.failure(IllegalStateException("Product room history is read-only"))
        }
        // LeftChat is signed by the chat signer, so the slot is released only after it was sent.
        return callController.endCall(chatId)
            .flatMap { notifyPeerLeftChat(chatId) }
            .flatMap {
                chatId.onContact { contactChat -> releaseChatSigner(contactChat.contactAccountId) }
                runCancellableCatching { deleteLocalChat(chatId) }
            }
    }

    fun subscribeIsIdentitySigningAllowed(chatId: ChatId): Flow<Boolean> {
        val contactChat = chatId.contactOrNull() ?: return flowOf { false }

        return identitySigningConsent.subscribe(contactChat.contactAccountId)
            .map { consent -> consent == IdentitySigningConsent.GRANTED }
    }

    suspend fun allowIdentitySigning(chatId: ChatId): Result<Unit> {
        val contactChat = chatId.contactOrNull() ?: return Result.success(Unit)

        return identitySigningConsent.allow(contactChat.contactAccountId)
    }

    suspend fun declineIdentitySigning(chatId: ChatId): Result<Unit> {
        val contactChat = chatId.contactOrNull() ?: return Result.success(Unit)

        return identitySigningConsent.decline(contactChat.contactAccountId)
    }

    private suspend fun releaseChatSigner(contactAccountId: AccountId) {
        chatSigners.release(contactAccountId).logFailure("Failed to release chat signer slot")
    }

    fun subscribeRevisions(chatId: ChatId): Flow<Map<ChatMessageId, MessageRevision>> {
        return chatEngine.subscribeRevisions(chatId)
    }

    suspend fun sendEdit(chatId: ChatId, messageId: ChatMessageId, newText: String) {
        chatEngine.editMessage(chatId, messageId, newText)
    }

    /** Each refusal of the product of the room from now on. Empty for a person chat. */
    fun observeRefusals(chatId: ChatId): Flow<NativeChatRefusal> = chatEngine.observeRefusals(chatId)

    /** The placeholder that the product of the room gives, while the room holds no message. Null for a person chat. */
    fun observeEmptyRoomText(chatId: ChatId, isEmptyRoom: Flow<Boolean>): Flow<String?> =
        combine(chatEngine.observeRoomPlaceholder(chatId), isEmptyRoom) { placeholder, empty ->
            placeholder?.takeIf { empty }
        }

    suspend fun getEditHistory(chatId: ChatId, messageId: ChatMessageId): List<MessageEditHistoryItem> {
        return chatEngine.getEditHistory(chatId, messageId)
    }

    @OptIn(ExperimentalTime::class)
    suspend fun reclaimPayment(chatId: ChatId, messageId: ChatMessageId): Result<Unit> {
        return withContext(coroutineDispatchers.io) {
            val message = chatEngine.getMessageById(chatId, messageId)
            val payment = message?.paymentContentOrNull()
            if (message == null || payment == null) {
                return@withContext Result.failure(IllegalStateException("No payment message $messageId to reclaim"))
            }

            reclaimHandedOffCoinsUseCase.reclaim(
                coins = payment.accountIdsByCoinKey().values.toList(),
                groupId = reclaimGroupOf(messageId),
                handedOffAt = message.timestampInstant,
            ).onSuccess { awaitReclaimStarted(chatId, messageId) }
        }
    }

    private suspend fun awaitReclaimStarted(chatId: ChatId, messageId: ChatMessageId) {
        chatEngine.subscribeMessageById(chatId, messageId).first { message ->
            val status = message?.paymentContentOrNull()?.status
            status is CoinagePayment.Status.Reclaiming || status is CoinagePayment.Status.Reclaimed
        }
    }

    suspend fun acceptIncomingRequest(contactAccountId: AccountId): Result<Unit> {
        return withContext(coroutineDispatchers.io) {
            contactsRepository.getContactResult(contactAccountId)
                .mapError { ChatRequestError.ContactNotFound }
                .flatMap { incomingChatRequestProcessor.acceptIncomingRequest(it) }
        }
    }

    suspend fun declineIncomingRequest(contactAccountId: AccountId): Result<Unit> {
        return withContext(coroutineDispatchers.io) {
            contactsRepository.getContactResult(contactAccountId)
                .mapError { ChatRequestError.ContactNotFound }
                .flatMap { incomingChatRequestProcessor.declineIncomingRequest(it) }
        }
    }

    suspend fun cancelOutgoingRequest(contactAccountId: AccountId): Result<Unit> {
        return withContext(coroutineDispatchers.io) {
            outgoingChatRequestCanceller.cancel(contactAccountId)
        }
    }

    private suspend fun notifyPeerLeftChat(chatId: ChatId): Result<Unit> {
        val contact = chatId.contactOrNull()?.let { contactsRepository.getContact(it.contactAccountId) }

        if (contact == null || contact.isPeerLeft || chatSessionManager.getSession(contact.accountId) == null) {
            return Result.success(Unit)
        }

        return runCancellableCatching {
            val message = chatEngine.sendUserMessage(
                chatId = chatId,
                content = ChatMessage.Content.LeftChat
            )

            withTimeoutOrNull(LEFT_CHAT_SENT_TIMEOUT) {
                chatMessageRepository.subscribeMessageStatus(message.id)
                    .first { it == ChatMessage.Status.IS_SENT || it == ChatMessage.Status.IS_DELIVERED }
            }
        }
            .flatMap { sentStatus -> if (sentStatus != null) Result.success(Unit) else Result.failure(LeftChatNotSentError()) }
            .logFailure("Failed to notify peer about leaving chat")
    }

    private fun getChatDisplay(startNewContact: OpenChatRequest.StartChatWithContact): ChatDisplay {
        return chatDisplayGenerator.generateAccountChatDisplay(
            accountId = startNewContact.contactAccountId,
            username = startNewContact.username?.getDisplayUsername(),
            avatarUrl = startNewContact.avatar
        )
    }

    companion object {
        private val LEFT_CHAT_SENT_TIMEOUT = 15.seconds
    }
}
