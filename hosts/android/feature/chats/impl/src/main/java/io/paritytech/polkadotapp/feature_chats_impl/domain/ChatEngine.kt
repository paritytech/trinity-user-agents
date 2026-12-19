package io.paritytech.polkadotapp.feature_chats_impl.domain

import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.Timestamp
import io.paritytech.polkadotapp.common.utils.diffed
import io.paritytech.polkadotapp.common.utils.filterNotNull
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.common.utils.flowOfAll
import io.paritytech.polkadotapp.common.utils.inBackground
import io.paritytech.polkadotapp.common.utils.mapToSet
import io.paritytech.polkadotapp.common.utils.requireNotNull
import io.paritytech.polkadotapp.common.utils.withFlowScope
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.data.repository.getAccountByIdOrThrow
import io.paritytech.polkadotapp.feature_chats_api.domain.ChatMessageSender
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtension
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtensionContext
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtensionInputSlot
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomResult
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ExternalExtension
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.NewMessagesRoomFilter
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatOverlay
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatPreview
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatFooterRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatHeaderRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatMenuRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatMessageRenderersById
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatOpenHandler
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatPreviewDelegatesById
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatPreviewRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomPreviewData
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.MessageDeliveryDelay
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.delayDelivery
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatConfig
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageDirection
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageReaction
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatOriginCustomConfiguration
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatVariant
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Contact
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ContactOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.MessageRevision
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Order
import io.paritytech.polkadotapp.feature_chats_api.domain.model.contactOrNull
import io.paritytech.polkadotapp.feature_chats_api.domain.model.extensionOrNull
import io.paritytech.polkadotapp.feature_chats_api.domain.usecase.DeleteRoomUseCase
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.CustomChatAppearance
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageProcessingRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRoomRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactsRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.CustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.MatchRendererCustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.MessageRevisionRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.getContactResult
import io.paritytech.polkadotapp.feature_chats_impl.data.rustchat.RustProductChatReader
import io.paritytech.polkadotapp.feature_chats_impl.domain.chatDisplay.ChatDisplayGenerator
import io.paritytech.polkadotapp.feature_chats_impl.domain.middleware.ChatExtensionRegistry
import io.paritytech.polkadotapp.feature_chats_impl.domain.middleware.getExtensionForChatResult
import io.paritytech.polkadotapp.feature_chats_impl.domain.middleware.observeAllExtensionsById
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatAvatar
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatDisplay
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatFailedSend
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatPagingState
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatSummary
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatSummaryBadge
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.LastMessageSummary
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.MessageEditHistoryItem
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ReplyQuotes
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.chatListOrder
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.toDomain
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.withListRow
import io.paritytech.polkadotapp.feature_chats_impl.domain.originDisplay.DmChatMessageOriginDisplayResolver
import io.paritytech.polkadotapp.feature_chats_impl.domain.originDisplay.MessageOriginDisplayResolver
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.launch
import timber.log.Timber
import uniffi.truapi.ChatListLine
import uniffi.truapi.ChatListRowFacts
import uniffi.truapi.NativeChatRefusal
import uniffi.truapi.chatListRow
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.reflect.KClass
import kotlinx.coroutines.flow.flowOf as flowOfValue

typealias CustomPreviewWithRenderer = Pair<ChatPreview.Custom<*>, CustomChatPreviewRenderer<*>>

@Singleton
class ChatEngine @Inject constructor(
    private val chatMessageRepository: ChatMessageRepository,
    private val chatMessageProcessingRepository: ChatMessageProcessingRepository,
    private val chatExtensionRegistry: ChatExtensionRegistry,
    private val accountRepository: AccountRepository,
    private val contactsRepository: ContactsRepository,
    private val messageRevisionRepository: MessageRevisionRepository,
    private val dmChatMessageOriginDisplayResolverFactory: DmChatMessageOriginDisplayResolver.Factory,
    private val chatDisplayGenerator: ChatDisplayGenerator,
    private val messageSaveProcessors: Set<@JvmSuppressWildcards ChatMessageSaveProcessor>,
    private val headerRenderers: Map<String, @JvmSuppressWildcards CustomChatHeaderRenderer>,
    private val originConfigurations: Map<String, @JvmSuppressWildcards ChatOriginCustomConfiguration>,
    private val chatRoomRepository: ChatRoomRepository,
    private val deleteRoomUseCase: DeleteRoomUseCase,
    private val rustProductChatReader: RustProductChatReader,
) : ChatMessageSender {
    private val savedMessagesFlow = MutableSharedFlow<ChatMessage>(extraBufferCapacity = 64)

    private val messagesChangedFlow = MutableSharedFlow<Unit>(extraBufferCapacity = 64)

    suspend fun getChatDisplay(chatId: ChatId): Result<ChatDisplay> {
        val defaultDisplay = when (val variant = chatId.chatVariant()) {
            is ChatVariant.Extension -> getDefaultChatExtensionDisplay(chatId)
            is ChatVariant.Contact -> getContactChatDisplay(variant)
        }

        val roomMetadata = chatRoomRepository.getRoomMetadata(chatId)

        return defaultDisplay.map { chatDisplayGenerator.applyRoomMetadata(roomMetadata, it) }
    }

    fun observeChatDisplay(chatId: ChatId): Flow<Result<ChatDisplay>> {
        return when (val variant = chatId.chatVariant()) {
            is ChatVariant.Contact -> contactsRepository.subscribeContact(variant.contactAccountId)
                .map { contact ->
                    Result.success(contact)
                        .requireNotNull { IllegalStateException("Contact with accountId=${variant.contactAccountId} not found") }
                        .map(::getContactChatDisplay)
                }

            is ChatVariant.Extension -> chatRoomRepository.observeRoomMetadata(chatId).map { roomMetadata ->
                getDefaultChatExtensionDisplay(chatId)
                    .map { chatDisplayGenerator.applyRoomMetadata(roomMetadata, it) }
            }
        }
    }

    fun getContactChatDisplay(contact: Contact): ChatDisplay {
        return chatDisplayGenerator.generateAccountChatDisplay(
            accountId = contact.accountId,
            username = contact.username,
            avatarUrl = contact.avatarUrl
        )
    }

    fun subscribeUserInputStateChat(chatId: ChatId): Flow<ChatUserInputState> {
        return flowOfAll {
            if (rustProductChatReader.isReadOnlyRoom(chatId)) {
                return@flowOfAll flowOfValue(ChatUserInputState.ReadOnlyHistory)
            }
            val extensionId = chatId.extensionOrNull()?.extensionId ?: return@flowOfAll flowOfValue(ChatUserInputState.Nothing)
            val chatExtension = chatExtensionRegistry.getExtension(extensionId) ?: return@flowOfAll flowOfValue(ChatUserInputState.Nothing)
            val input = chatExtension.observeChatUserInputState(chatId)
            val room = rustProductChatReader.ref(chatId) ?: return@flowOfAll input
            combine(input, rustProductChatReader.roomExistsFlow(room)) { state, exists ->
                if (exists) state else ChatUserInputState.ChatRemoved
            }
        }
    }

    private fun ChatExtension.observeChatUserInputState(chatId: ChatId): Flow<ChatUserInputState> {
        return observeInputSlot(chatId).map { slot ->
            when (slot) {
                ChatExtensionInputSlot.TextInput -> ChatUserInputState.SendMessage(
                    paymentState = ChatUserInputState.SendMessage.Payment.NotAvailable,
                    attachmentsSupported = false
                )
                ChatExtensionInputSlot.Hidden -> ChatUserInputState.Nothing
                ChatExtensionInputSlot.ReadOnly -> ChatUserInputState.ReadOnlyHistory
                is ChatExtensionInputSlot.Card -> ChatUserInputState.ExtensionCard(slot.renderer)
            }
        }
    }

    suspend fun getDefaultChatExtensionDisplay(chatId: ChatId): Result<ChatDisplay> {
        return chatExtensionRegistry.getExtensionForChatResult(chatId)
            .map { extension ->
                val defaultMetadata = extension.defaultRoomMetadata ?: return@map null

                val letterAvatar = ChatAvatar.Account(defaultMetadata.name, themeSeed = chatId.value.value)
                val avatar = defaultMetadata.icon?.let { ChatAvatar.Url(it, placeholder = letterAvatar) } ?: letterAvatar

                ChatDisplay(defaultMetadata.name, avatar)
            }.requireNotNull()
    }

    suspend fun originDisplayResolver(chatId: ChatId): MessageOriginDisplayResolver {
        val contactVariant = chatId.contactOrNull()
        val contact = contactVariant?.let { contactsRepository.getContact(it.contactAccountId) }
        val ourAccountId = getOurAccountId(contact)

        return dmChatMessageOriginDisplayResolverFactory.create(
            chatDisplay = getChatDisplay(chatId).getOrThrow(),
            ourAccountId = ourAccountId,
        )
    }

    private suspend fun getOurAccountId(contact: Contact?): AccountId {
        val ourAccount = if (contact != null) {
            accountRepository.getAccountByIdOrThrow(contact.ourMetaAccountId)
        } else {
            accountRepository.getWalletAccount()
        }

        return ourAccount.defaultAccountId()
    }

    fun subscribeReactions(chatId: ChatId): Flow<Map<ChatMessageId, List<ChatMessageReaction>>> {
        return chatMessageRepository.subscribeReactions(chatId).map { reactions ->
            reactions.groupBy { it.messageId }
        }.inBackground()
    }

    /** Reaction summaries of the Rust product room, or an empty map for other chats. */
    fun subscribeReactionSummaries(chatId: ChatId): Flow<Map<ChatMessageId, List<ChatMessageUiModel.Reaction>>> {
        return flowOfAll {
            val roomRef = rustProductChatReader.ref(chatId)
            if (roomRef != null) {
                rustProductChatReader.reactionSummariesFlow(roomRef)
            } else {
                flowOfValue(emptyMap())
            }
        }.inBackground()
    }

    fun subscribeMessagesFeed(chatId: ChatId): Flow<List<ChatMessage>> {
        return flowOfAll {
            val customContentDecoder = getCustomContentDecoder(chatId)
            chatMessageRepository.subscribeMessages(chatId, customContentDecoder)
        }.inBackground()
    }

    fun subscribeMessageById(chatId: ChatId, messageId: ChatMessageId): Flow<ChatMessage?> {
        return flowOfAll {
            val roomRef = rustProductChatReader.ref(chatId)
            if (roomRef != null) {
                rustProductChatReader.messageFlow(chatId, roomRef, messageId)
            } else {
                val customContentDecoder = getCustomContentDecoder(chatId)
                chatMessageRepository.subscribeMessageById(messageId, customContentDecoder)
            }
        }.inBackground()
    }

    /** Each refusal of the product of a room it hosts from now on. Empty for other chats. */
    fun observeRefusals(chatId: ChatId): Flow<NativeChatRefusal> = flowOfAll {
        val roomRef = rustProductChatReader.ref(chatId)
        if (roomRef != null) rustProductChatReader.refusalsFlow(roomRef) else emptyFlow()
    }.inBackground()

    /** The ends of the window of a room whose product keeps its messages; every other chat is complete. */
    fun subscribePaging(chatId: ChatId): Flow<ChatPagingState> = flowOfAll {
        val roomRef = rustProductChatReader.ref(chatId)
        if (roomRef != null) rustProductChatReader.pagingFlow(roomRef) else flowOfValue(ChatPagingState.COMPLETE)
    }.inBackground()

    /** What replies quote outside the window of a room whose product keeps its messages; every other chat has none. */
    fun subscribeReplyQuotes(chatId: ChatId): Flow<ReplyQuotes> = flowOfAll {
        val roomRef = rustProductChatReader.ref(chatId)
        if (roomRef != null) rustProductChatReader.replyQuotesFlow(chatId, roomRef) else flowOfValue(ReplyQuotes.NONE)
    }.inBackground()

    suspend fun loadOlderMessages(chatId: ChatId) {
        rustProductChatReader.ref(chatId)?.let { rustProductChatReader.loadOlderMessages(it) }
    }

    suspend fun loadNewerMessages(chatId: ChatId) {
        rustProductChatReader.ref(chatId)?.let { rustProductChatReader.loadNewerMessages(it) }
    }

    /** Replaces the window of a room whose product keeps its messages with its newest page. */
    suspend fun showNewestMessages(chatId: ChatId) {
        rustProductChatReader.ref(chatId)?.let { rustProductChatReader.showNewestMessages(it) }
    }

    /** Pages until the window holds the message. False for a chat that does not page, or that has no such message. */
    suspend fun jumpToMessage(chatId: ChatId, messageId: ChatMessageId): Boolean {
        val roomRef = rustProductChatReader.ref(chatId) ?: return false
        return rustProductChatReader.jumpToMessage(roomRef, messageId)
    }

    /** The messages of the user that cannot reach the product, with what the user can do about each. */
    fun subscribeFailedSends(chatId: ChatId): Flow<Map<ChatMessageId, ChatFailedSend>> = flowOfAll {
        val roomRef = rustProductChatReader.ref(chatId)
        if (roomRef != null) rustProductChatReader.failedSendsFlow(roomRef) else flowOfValue(emptyMap())
    }.inBackground()

    /** Sends a message of the user that failed again under its id. False when its failure does not allow it. */
    suspend fun retryFailedSend(chatId: ChatId, messageId: ChatMessageId): Boolean {
        val roomRef = rustProductChatReader.ref(chatId) ?: return false
        return rustProductChatReader.retryFailedSend(roomRef, messageId)
    }

    /** Drops a message of the user that failed. */
    suspend fun discardFailedSend(chatId: ChatId, messageId: ChatMessageId): Boolean {
        val roomRef = rustProductChatReader.ref(chatId) ?: return false
        return rustProductChatReader.discardFailedSend(roomRef, messageId)
    }

    suspend fun sendFailedTextAgain(chatId: ChatId, messageId: ChatMessageId): Boolean {
        val roomRef = rustProductChatReader.ref(chatId) ?: return false
        return rustProductChatReader.sendFailedTextAgain(roomRef, messageId)
    }

    /** Whether the product of the chat's room keeps its messages, so the user can delete what they wrote. */
    fun subscribeKeptByProduct(chatId: ChatId): Flow<Boolean> = flowOfAll {
        val roomRef = rustProductChatReader.ref(chatId)
        if (roomRef != null) rustProductChatReader.keptByProductFlow(roomRef) else flowOfValue(false)
    }.inBackground()

    /** Deletes a message of the user in a room whose product keeps its messages; does nothing in any other chat. */
    suspend fun deleteProductKeptMessage(chatId: ChatId, messageId: ChatMessageId) {
        rustProductChatReader.ref(chatId)?.let { rustProductChatReader.deleteInProductKeptRoom(it, messageId) }
    }

    /**
     * Toggles the user's reaction in a room whose product keeps its messages, where the core applies the toggle. False
     * for any other chat: the caller sends the reaction changes itself.
     */
    suspend fun toggleProductKeptReaction(chatId: ChatId, messageId: ChatMessageId, emoji: String): Boolean {
        val roomRef = rustProductChatReader.ref(chatId) ?: return false
        return rustProductChatReader.toggleProductKeptReaction(roomRef, messageId, emoji)
    }

    /** The empty-room text a product declared for its room, or null for other chats. */
    fun observeRoomPlaceholder(chatId: ChatId): Flow<String?> = flowOfAll {
        val roomRef = rustProductChatReader.ref(chatId)
        if (roomRef != null) {
            rustProductChatReader.placeholderFlow(roomRef)
        } else {
            flowOfValue(null)
        }
    }.inBackground()

    fun subscribeOutgoingMessagesByStatus(
        chatId: ChatId,
        status: ChatMessage.Status,
    ): Flow<List<ChatMessage>> {
        return withFlowScope {
            val customContentDecoder = getCustomContentDecoder(chatId)

            chatMessageRepository.subscribeOutgoingMessagesByStatus(chatId, status, customContentDecoder)
        }.inBackground()
    }
    fun observeMessagesChanged(): Flow<Unit> = messagesChangedFlow

    fun subscribeMessages(
        chatId: ChatId,
        type: KClass<out ChatMessage.Content>,
        status: ChatMessage.Status,
        direction: ChatMessageDirection
    ): Flow<List<ChatMessage>> = withFlowScope {
        val customContentDecoder = getCustomContentDecoder(chatId)
        chatMessageRepository.subscribeMessages(
            chatId = chatId,
            type = type,
            status = status,
            direction = direction,
            customContentDecoder = customContentDecoder
        )
    }

    context(scope: ComputationalScope)
    fun subscribeCallSignaling(): Flow<List<ChatMessage>> {
        return observeGlobalContentDecoder().flatMapLatest { contentDecoder ->
            chatMessageRepository.subscribeCallSignalingMessages(contentDecoder)
        }.inBackground()
    }

    context(scope: ComputationalScope)
    fun subscribeChatSummaries(): Flow<List<ChatSummary>> {
        return observeGlobalContentDecoder().flatMapLatest { contentDecoder ->
            val roomSummaries = chatMessageRepository.subscribeLastMessageSummaries(contentDecoder)
            val rustSummaries = chatExtensionRegistry.observeActiveExtensions()
                .flatMapLatest { extensions -> rustProductChatReader.summariesFlow(extensions.map { it.id }) }
            val allChatSummaries = combine(roomSummaries, rustSummaries) { room, rust ->
                val roomChatIds = room.mapToSet { it.chatId }
                room + rust.filterNot { it.chatId in roomChatIds }
            }
            val visibleRoomIds = allChatSummaries.map { summaries -> summaries.mapToSet { it.chatId } }
                .distinctUntilChanged()

            val customPreviews = visibleRoomIds.flatMapLatest { customPreviews(it) }

            combine(allChatSummaries, customPreviews) { summaries, previews ->
                chatListOrder(summaries.map { createChatSummary(it, previews[it.chatId]) })
            }
        }
            .inBackground()
    }

    context(scope: ComputationalScope)
    private fun customPreviews(roomIds: Set<ChatId>): Flow<Map<ChatId, CustomPreviewWithRenderer?>> {
        return observeAllCustomChatPreviewDelegates(roomIds)
            .flatMapLatest { delegatesMap ->
                if (delegatesMap.isEmpty()) return@flatMapLatest flowOfValue(emptyMap())

                val previewsByChatIdFlows = delegatesMap
                    .mapNotNull { (chatId, delegate) ->
                        delegate.provider.provide()
                            .onStart { emit(null) }
                            .catch {
                                emit(null)

                                Timber.e(it, "Failed to get preview data for ${chatId.chatVariant()}")
                            }
                            .distinctUntilChanged()
                            .map { customPreview ->
                                val pair = customPreview?.let { it to delegate.renderer }
                                chatId to pair
                            }
                    }

                combine(previewsByChatIdFlows) { it.toMap() }
            }
    }

    fun getChatConfig(chatId: ChatId): Flow<ChatConfig> {
        return flowOf { chatExtensionRegistry.getExtensionForChat(chatId) }
            .flatMapLatest { extension ->
                extension?.observeChatConfig(chatId) ?: flowOfValue(ChatConfig.Default)
            }
    }

    suspend fun awaitMessage(chatMessageId: ChatMessageId): ChatMessage {
        return observeGlobalContentDecoder()
            .flatMapLatest { chatMessageRepository.subscribeMessageById(chatMessageId, it) }
            .filterNotNull()
            .first()
    }

    context(scope: ComputationalScope)
    override fun startExtensions() {
        scope.launch {
            val globalDecoder = getGlobalContentDecoder()

            chatExtensionRegistry.getStaticExtensions().forEach { chatExtension ->
                val context = RealChatExtensionContext(scope, chatExtension.id, globalDecoder)
                with(context) { chatExtension.startGlobalWork() }
            }

            launchExternalExtensions(globalDecoder)
        }
    }

    context(scope: ComputationalScope)
    private fun launchExternalExtensions(
        globalDecoder: CustomContentDecoder,
    ) {
        val activeExtensions = mutableMapOf<String, ExternalExtension>()

        chatExtensionRegistry.observeExternalExtensions()
            .diffed()
            .onEach { diff ->
                diff.removed.forEach { extension ->
                    activeExtensions.remove(extension.identifier)?.dispose()
                }

                diff.updated.forEach { newExtension ->
                    activeExtensions.remove(newExtension.identifier)?.dispose()
                    val context = RealChatExtensionContext(scope, newExtension.id, globalDecoder)
                    with(context) { newExtension.startGlobalWork() }
                    activeExtensions[newExtension.identifier] = newExtension
                }

                diff.added.forEach { extension ->
                    val context = RealChatExtensionContext(scope, extension.id, globalDecoder)
                    with(context) { extension.startGlobalWork() }
                    activeExtensions[extension.identifier] = extension
                }
            }
            .launchIn(scope)
    }

    suspend fun sendAttachment(
        chatId: ChatId,
        content: ChatMessage.Content.RichText,
        replyToMessageId: String?
    ): ChatMessage {
        checkNotReadOnlyRoom(chatId)
        val message = ChatMessage.new(
            chatId = chatId,
            content = content,
            origin = ChatMessageOrigin.User,
            status = ChatMessage.Status.PROCESSING,
            replyToMessageId = replyToMessageId
        )
        saveMessage(message)
        return message
    }

    override suspend fun sendUserMessage(
        messageId: ChatMessageId,
        chatId: ChatId,
        content: ChatMessage.Content,
        replyToMessageId: String?,
        onSaved: suspend () -> Unit,
    ): ChatMessage {
        checkNotReadOnlyRoom(chatId)
        val initialStatus = determineInitialMessageStatus(chatId)
        val message = ChatMessage.new(
            messageId = messageId,
            chatId = chatId,
            content = content,
            origin = ChatMessageOrigin.User,
            status = initialStatus,
            replyToMessageId = replyToMessageId
        )
        val roomRef = rustProductChatReader.ref(chatId)
        if (roomRef != null) {
            val text = (content as? ChatMessage.Content.Text)?.text
            val taken = text?.let { rustProductChatReader.sendToProductKeptRoom(roomRef, it, replyToMessageId) }
            if (taken != null) {
                // The window shows the message once the product created it; the store keeps nothing of it.
                if (taken) onSaved()
                return message
            }
            val saved = rustProductChatReader.appendUserMessage(chatId, roomRef, message)
            onSaved()
            // The store picks one route per message: a room registered for user actions hears of it from the
            // core, so handing it to the bot as well would deliver it twice.
            if (saved.hostPostsToProduct) savedMessagesFlow.tryEmit(saved.message)
            messagesChangedFlow.tryEmit(Unit)
            return saved.message
        }
        saveMessage(message, onSaved = onSaved)
        return message
    }

    suspend fun sendBotMessage(botId: ChatExtensionId, content: ChatMessage.Content, deliveryDelay: MessageDeliveryDelay) {
        val chatId = ChatId.fromChatBotId(botId)
        checkNotReadOnlyRoom(chatId)

        val botMessage = ChatMessage.new(
            chatId = chatId,
            content = content,
            origin = ChatMessageOrigin.Extension(botId),
            status = ChatMessage.Status.IS_READ
        )
        deliveryDelay.delayDelivery()
        saveMessage(botMessage)
    }

    suspend fun getFooterRendererForChat(chatId: ChatId): CustomChatFooterRenderer? {
        return chatExtensionRegistry.getExtensionForChat(chatId)?.customFooterRenderer(chatId)
    }

    suspend fun getMenuRendererForChat(chatId: ChatId): CustomChatMenuRenderer? {
        return chatExtensionRegistry.getExtensionForChat(chatId)?.customMenuRenderer(chatId)
    }

    suspend fun getOpenHandlerForChat(chatId: ChatId): CustomChatOpenHandler? {
        return chatExtensionRegistry.getExtensionForChat(chatId)?.customOpenHandler(chatId)
    }

    suspend fun getCustomAppearanceForChat(chatId: ChatId): CustomChatAppearance? {
        return chatExtensionRegistry.getExtensionForChat(chatId)?.customChatAppearance(chatId)
    }

    suspend fun animatesMessageReveal(chatId: ChatId): Boolean {
        return chatExtensionRegistry.getExtensionForChat(chatId)?.animatesMessageReveal(chatId) ?: false
    }

    suspend fun getLastRevealedTimestamp(chatId: ChatId): Timestamp? {
        val extensionId = chatId.extensionOrNull()?.extensionId ?: return null
        return chatMessageProcessingRepository.getLastRevealedTimestamp(extensionId)
    }

    suspend fun setLastRevealedTimestamp(chatId: ChatId, timestamp: Timestamp) {
        val extensionId = chatId.extensionOrNull()?.extensionId ?: return
        chatMessageProcessingRepository.setLastRevealedTimestamp(extensionId, timestamp)
    }

    suspend fun getHeaderRendererForChat(chatId: ChatId): CustomChatHeaderRenderer? {
        val contactAccountId = chatId.contactOrNull()?.contactAccountId ?: return null
        val contact = contactsRepository.getContact(contactAccountId) ?: return null
        return headerRenderers[contact.origin]
    }

    fun findOriginConfiguration(origin: ContactOrigin) = originConfigurations[origin]

    suspend fun saveMessage(
        chatMessage: ChatMessage,
        onConflict: ChatMessageSaveConflictStrategy = ChatMessageSaveConflictStrategy.REPLACE,
        placement: ChatMessagePlacement = ChatMessagePlacement.Latest,
        isFromSync: Boolean = false,
        onSaved: suspend () -> Unit = {},
    ): Boolean {
        checkNotRustProductRoom(chatMessage.chatId)
        checkNotReadOnlyRoom(chatMessage.chatId)
        val customContentDecoder = getCustomContentDecoder(chatMessage.chatId)
        var saved = false

        // A processor's writes (e.g. an acceptance's request state and peer device) commit with the message or not at all.
        contactsRepository.withTransaction {
            saved = chatMessageRepository.saveMessage(chatMessage, customContentDecoder, onConflict, placement, onSaved)
            if (saved) messageSaveProcessors.forEach { it.onMessageSaved(chatMessage, isFromSync) }
        }

        if (saved) {
            savedMessagesFlow.tryEmit(chatMessage)
            messagesChangedFlow.tryEmit(Unit)
        }

        return saved
    }

    suspend fun saveMessages(
        chatMessages: List<ChatMessage>,
        onConflict: ChatMessageSaveConflictStrategy = ChatMessageSaveConflictStrategy.REPLACE,
        placement: ChatMessagePlacement,
    ): List<ChatMessage> {
        if (chatMessages.isEmpty()) return emptyList()
        chatMessages.firstOrNull { rustProductChatReader.ref(it.chatId) != null }?.let { message ->
            checkNotRustProductRoom(message.chatId)
        }

        val customContentDecoder = getGlobalContentDecoder()
        var savedMessages = emptyList<ChatMessage>()

        contactsRepository.withTransaction {
            savedMessages = chatMessageRepository.saveMessages(chatMessages, customContentDecoder, onConflict, placement)
            savedMessages.forEach { saved -> messageSaveProcessors.forEach { it.onMessageSaved(saved, isFromSync = false) } }
        }

        savedMessages.forEach { saved -> savedMessagesFlow.tryEmit(saved) }

        if (savedMessages.isNotEmpty()) {
            messagesChangedFlow.tryEmit(Unit)
        }

        return savedMessages
    }

    suspend fun markMessageAsRead(messageId: ChatMessageId) {
        chatMessageRepository.updateMessageStatus(messageId, ChatMessage.Status.IS_READ)
    }

    suspend fun updateMessageStatus(messageId: ChatMessageId, status: ChatMessage.Status) {
        chatMessageRepository.updateMessageStatus(messageId, status)
        messagesChangedFlow.tryEmit(Unit)
    }

    suspend fun updateMessageContent(
        chatId: ChatId,
        messageId: ChatMessageId,
        content: ChatMessage.Content
    ) {
        checkNotRustProductRoom(chatId)
        checkNotReadOnlyRoom(chatId)
        val contentDecoder = getCustomContentDecoder(chatId)
        chatMessageRepository.updateMessageContent(messageId, content, contentDecoder)
        messagesChangedFlow.tryEmit(Unit)
    }

    suspend fun getCustomRenderersForChat(chatId: ChatId): CustomChatMessageRenderersById {
        return chatExtensionRegistry.getExtensionForChat(chatId)
            ?.customMessageRenderers()
            ?.associateBy { it.id }
            ?: emptyMap()
    }

    fun observeActiveCustomMessageRenderers(): Flow<CustomChatMessageRenderersById> {
        return chatExtensionRegistry.observeActiveExtensions()
            .map { bots -> bots.messageRenderersById() }
    }

    fun observeActiveOverlays(): Flow<List<ChatOverlay>> {
        return chatExtensionRegistry.observeActiveExtensions()
            .map { extensions ->
                extensions.mapNotNull { ext ->
                    ext.customGlobalOverlayRenderer()?.let { renderer ->
                        ChatOverlay(
                            renderer = renderer,
                            ownedFragmentClasses = ext.ownedFragmentClasses(),
                        )
                    }
                }
            }
    }

    fun observeAllCustomChatPreviewDelegates(chatIds: Collection<ChatId>): Flow<CustomChatPreviewDelegatesById> {
        return chatExtensionRegistry.observeAllExtensionsById()
            .map { extensions ->
                chatIds.associateWith { chatId ->
                    val extensionId = chatId.extensionOrNull()?.extensionId ?: return@associateWith null
                    val extension = extensions[extensionId] ?: return@associateWith null

                    extension.customChatPreviewDelegate(chatId)
                }
                    .filterNotNull()
            }
    }

    suspend fun getAllCustomMessageRenderers(): CustomChatMessageRenderersById {
        return chatExtensionRegistry.getAllExtensions().messageRenderersById()
    }

    private fun List<ChatExtension>.messageRenderersById(): CustomChatMessageRenderersById {
        return flatMap { it.customMessageRenderers() }
            .associateBy { it.id }
    }

    private suspend fun getContactChatDisplay(chatId: ChatVariant.Contact): Result<ChatDisplay> {
        return contactsRepository.getContactResult(chatId.contactAccountId)
            .map(::getContactChatDisplay)
    }

    private fun determineInitialMessageStatus(chatId: ChatId): ChatMessage.Status {
        return when (chatId.chatVariant()) {
            is ChatVariant.Extension -> ChatMessage.Status.IS_DELIVERED
            is ChatVariant.Contact -> ChatMessage.Status.NEW
        }
    }

    fun subscribeRevisions(chatId: ChatId): Flow<Map<ChatMessageId, MessageRevision>> {
        return flowOfAll {
            val roomRef = rustProductChatReader.ref(chatId)
            if (roomRef != null) {
                rustProductChatReader.revisionsFlow(chatId, roomRef)
            } else {
                val decoder = getCustomContentDecoder(chatId)
                messageRevisionRepository.subscribeRevisions(chatId, decoder)
            }
        }
    }

    suspend fun saveRevision(
        messageId: ChatMessageId,
        content: ChatMessage.Content,
        chatId: ChatId,
        timestamp: Long
    ) {
        checkNotReadOnlyRoom(chatId)
        messageRevisionRepository.saveRevision(
            messageId = messageId,
            content = content,
            chatId = chatId,
            timestamp = timestamp,
            customContentDecoder = getCustomContentDecoder(chatId)
        )
    }

    suspend fun editMessage(chatId: ChatId, messageId: ChatMessageId, newText: String) {
        checkNotReadOnlyRoom(chatId)
        val roomRef = rustProductChatReader.ref(chatId)
        if (roomRef != null) {
            if (rustProductChatReader.editInProductKeptRoom(roomRef, messageId, newText)) return
            rustProductChatReader.editUserMessage(chatId, roomRef, messageId, newText)
            messagesChangedFlow.tryEmit(Unit)
            return
        }
        val decoder = getCustomContentDecoder(chatId)
        val oldMessage = chatMessageRepository.getMessageById(chatId, messageId, decoder)
        val attachments = (oldMessage?.content as? ChatMessage.Content.RichText)?.attachments.orEmpty()

        val timestamp = System.currentTimeMillis()
        val newContent = ChatMessage.Content.RichText(newText, attachments)

        saveRevision(
            messageId = messageId,
            content = newContent,
            chatId = chatId,
            timestamp = timestamp
        )

        sendUserMessage(
            chatId = chatId,
            content = ChatMessage.Content.Edited(messageId, newContent)
        )
    }

    suspend fun getEditHistory(chatId: ChatId, messageId: ChatMessageId): List<MessageEditHistoryItem> {
        val roomRef = rustProductChatReader.ref(chatId)
        if (roomRef != null) {
            return rustProductChatReader.editHistory(chatId, roomRef, messageId)
        }
        val decoder = getCustomContentDecoder(chatId)

        val currentMessage = chatMessageRepository.getMessageById(chatId, messageId, decoder)

        val currentRevision = currentMessage?.let { message ->
            message.getText()?.let { MessageEditHistoryItem(it, message.timestamp) }
        } ?: return emptyList()

        val previousRevisions = messageRevisionRepository
            .getRevisionsForMessage(messageId, decoder)
            .mapNotNull {
                val text = it.getText() ?: return@mapNotNull null
                MessageEditHistoryItem(text, it.timestamp)
            }

        return previousRevisions + currentRevision
    }

    suspend fun getMessageById(chatId: ChatId, messageId: ChatMessageId): ChatMessage? {
        val roomRef = rustProductChatReader.ref(chatId)
        if (roomRef != null) {
            return rustProductChatReader.messageById(chatId, roomRef, messageId)
        }
        return chatMessageRepository.getMessageById(chatId, messageId, getCustomContentDecoder(chatId))
    }

    suspend fun markVisibleProductMessage(chatId: ChatId, messageId: ChatMessageId): Boolean {
        val room = rustProductChatReader.ref(chatId) ?: return false
        rustProductChatReader.markSeenForMessageIds(room, listOf(messageId))
        return true
    }

    suspend fun placeRustUserReaction(chatId: ChatId, messageId: ChatMessageId, emoji: String): Boolean {
        if (rustProductChatReader.isReadOnlyRoom(chatId)) return true
        val roomRef = rustProductChatReader.ref(chatId) ?: return false
        rustProductChatReader.placeUserReaction(roomRef, messageId, emoji)
        return true
    }

    suspend fun removeRustUserReaction(chatId: ChatId, messageId: ChatMessageId, emoji: String): Boolean {
        if (rustProductChatReader.isReadOnlyRoom(chatId)) return true
        val roomRef = rustProductChatReader.ref(chatId) ?: return false
        rustProductChatReader.removeUserReaction(roomRef, messageId, emoji)
        return true
    }

    private suspend fun checkNotRustProductRoom(chatId: ChatId) {
        if (rustProductChatReader.ref(chatId) != null) {
            throw IllegalStateException("Product room writes go through the Rust chat store")
        }
    }

    private fun checkNotReadOnlyRoom(chatId: ChatId) {
        if (rustProductChatReader.isReadOnlyRoom(chatId)) {
            throw IllegalStateException("Product room history is read-only")
        }
    }

    fun isReadOnlyRoom(chatId: ChatId): Boolean = rustProductChatReader.isReadOnlyRoom(chatId)

    private fun ChatMessage.getText() = (content as? ChatMessage.Content.Text)?.text ?: (content as? ChatMessage.Content.RichText)?.text

    private fun MessageRevision.getText() = (content as? ChatMessage.Content.Text)?.text ?: (content as? ChatMessage.Content.RichText)?.text

    private suspend fun getCustomContentDecoder(chatId: ChatId): CustomContentDecoder {
        return MatchRendererCustomContentDecoder(getCustomRenderersForChat(chatId))
    }

    private suspend fun getGlobalContentDecoder(): CustomContentDecoder {
        return MatchRendererCustomContentDecoder(getAllCustomMessageRenderers())
    }

    private fun observeGlobalContentDecoder(): Flow<CustomContentDecoder> {
        return observeActiveCustomMessageRenderers().map(::MatchRendererCustomContentDecoder)
    }

    private inner class RealChatExtensionContext(
        override val scope: ComputationalScope,
        private val extensionId: ChatExtensionId,
        private val contentDecoder: CustomContentDecoder,
    ) : ChatExtensionContext {
        override suspend fun createRoom(request: CreateRoomRequest): CreateRoomResult {
            checkNotRustProductRoom(request.chatId)
            checkNotReadOnlyRoom(request.chatId)
            return chatRoomRepository.createRoom(request)
        }

        override suspend fun deleteRoom(chatId: ChatId) {
            checkNotReadOnlyRoom(chatId)
            deleteRoomUseCase.invoke(chatId)
        }

        override suspend fun updateRoomMetadata(chatId: ChatId, metadata: RoomMetadata) {
            checkNotRustProductRoom(chatId)
            checkNotReadOnlyRoom(chatId)
            chatRoomRepository.updateRoomMetadata(chatId, metadata)
        }

        override suspend fun sendMessage(chatId: ChatId, content: ChatMessage.Content): ChatMessage {
            checkNotRustProductRoom(chatId)
            checkNotReadOnlyRoom(chatId)
            return ChatMessage.new(
                chatId = chatId,
                content = content,
                origin = ChatMessageOrigin.Extension(extensionId),
            ).also {
                saveMessage(it)
            }
        }

        override suspend fun modifyMessage(chatId: ChatId, messageId: ChatMessageId, content: ChatMessage.Content) {
            checkNotRustProductRoom(chatId)
            checkNotReadOnlyRoom(chatId)
            chatMessageRepository.updateMessageContent(messageId, content, contentDecoder)
        }

        override suspend fun removeMessage(chatId: ChatId, messageId: ChatMessageId) {
            checkNotRustProductRoom(chatId)
            checkNotReadOnlyRoom(chatId)
            chatMessageRepository.removeMessage(messageId)
        }

        override suspend fun getPersistedMessages(chatId: ChatId): List<ChatMessage> {
            val roomRef = rustProductChatReader.ref(chatId)
            if (roomRef != null) {
                return rustProductChatReader.persistedMessages(chatId, roomRef)
            }
            return chatMessageRepository.getMessages(chatId, contentDecoder)
        }

        override suspend fun setWelcomeMessages(chatId: ChatId, messageBuilder: () -> List<ChatMessage.Content>) {
            if (!chatMessageProcessingRepository.hasBotSentWelcomeMessage(extensionId)) {
                messageBuilder().forEach { content ->
                    sendMessage(chatId, content)
                }
                chatMessageProcessingRepository.markWelcomeMessageSent(extensionId)
            }
        }

        override fun subscribeNewMessages(
            roomFilter: NewMessagesRoomFilter,
            contentTypes: Collection<KClass<out ChatMessage.Content>>?,
        ): Flow<ChatMessage> {
            return savedMessagesFlow
                .filter { msg -> roomFilter.matches(msg.chatId) }
                .filter { msg -> contentTypes == null || contentTypes.any { it.isInstance(msg.content) } }
        }

        override suspend fun getUnprocessedMessages(
            roomIds: Collection<ChatId>?,
            contentTypes: Collection<KClass<out ChatMessage.Content>>?,
        ): List<ChatMessage> {
            val unprocessed = chatMessageProcessingRepository.getUnprocessedMessages(extensionId)

            return unprocessed
                .map { it.toDomain(contentDecoder) }
                .filter { msg -> roomIds == null || msg.chatId in roomIds.toSet() }
                .filter { msg -> contentTypes == null || contentTypes.any { it.isInstance(msg.content) } }
        }

        override suspend fun markMessageProcessed(chatId: ChatId, messageId: ChatMessageId) {
            chatMessageProcessingRepository.markMessageProcessedByExtension(
                extensionId = extensionId,
                messageId = messageId,
                chatId = chatId,
            )
        }

        override fun subscribeOwnRooms(): Flow<List<ChatId>> {
            return chatRoomRepository.subscribeRoomsByExtension(extensionId)
        }
    }
}

enum class ChatMessageSaveConflictStrategy {
    REPLACE,
    IGNORE
}

inline fun <reified T : ChatMessage.Content> ChatEngine.subscribeMessages(
    chatId: ChatId,
    status: ChatMessage.Status,
    direction: ChatMessageDirection
) = subscribeMessages(chatId, T::class, status, direction)

private fun createChatSummary(
    messageSummary: LastMessageSummary,
    customPreview: CustomPreviewWithRenderer?,
): ChatSummary {
    val lastMessage = messageSummary.lastMessage
    val customChatPreview = customPreview?.first
    val defaultTimestamp = lastMessage?.timestamp ?: messageSummary.chatCreatedAt

    val timestamp = when (customChatPreview?.order) {
        Order.PinToTop -> System.currentTimeMillis()
        Order.ByTimestamp -> defaultTimestamp
        null -> defaultTimestamp
    }

    // When the custom preview defers to the last message (FromMessage) we drop it into a
    // regular ChatPreview.Message but keep the custom Order so pinning still works.
    val preview = when {
        customChatPreview != null && customChatPreview.data is CustomPreviewData.FromMessage -> {
            if (lastMessage != null) ChatPreview.Message(lastMessage, order = customChatPreview.order)
            else ChatPreview.EmptyChat
        }

        customChatPreview != null -> customChatPreview
        lastMessage != null -> ChatPreview.Message(lastMessage)
        else -> ChatPreview.EmptyChat
    }

    // Renderer only applies when we actually kept the Custom preview with a renderer payload.
    val customPreviewRenderer = if (preview is ChatPreview.Custom<*>) customPreview?.second else null

    val base = ChatSummary(
        timestamp = timestamp,
        lastMessageSortOrder = messageSummary.lastMessageSortOrder,
        chatId = messageSummary.chatId,
        badge = createBadge(messageSummary, customChatPreview),
        preview = preview,
        order = customChatPreview?.order ?: Order.ByTimestamp,
        roomMetadata = messageSummary.roomMetadata,
        hasUnseenReaction = messageSummary.hasUnseenReaction,
        fromProductStore = messageSummary.fromProductStore,
        storedPreview = messageSummary.storedPreview,
        customPreviewRenderer = customPreviewRenderer,
    )
    if (!messageSummary.fromProductStore) return base

    val row = chatListRow(
        ChatListRowFacts(
            storedConfig = messageSummary.storedConfig,
            storedPreview = messageSummary.storedPreview,
            hostUnseenReaction = base.hasUnseenReaction,
        ),
    )
    val withRow = base.withListRow(row)
    val productTime = withRow.productTime ?: when {
        base.preview !is ChatPreview.EmptyChat -> base.timestamp
        else -> (row.line as? ChatListLine.Message)?.v1?.timestamp?.toLong()
    }
    return withRow.copy(productTime = productTime)
}

private fun createBadge(messageSummary: LastMessageSummary, customPreview: ChatPreview.Custom<*>?): ChatSummaryBadge {
    return when (customPreview?.badgeStyle) {
        null, ChatPreview.Custom.BadgeStyle.UNREAD -> createUnseenBadge(messageSummary.unseenCount)
        ChatPreview.Custom.BadgeStyle.NOTIFICATION -> ChatSummaryBadge.Notification
        ChatPreview.Custom.BadgeStyle.NONE -> ChatSummaryBadge.None
    }
}

private fun createUnseenBadge(count: Int) = if (count > 0) {
    ChatSummaryBadge.Unread(count)
} else {
    ChatSummaryBadge.None
}
