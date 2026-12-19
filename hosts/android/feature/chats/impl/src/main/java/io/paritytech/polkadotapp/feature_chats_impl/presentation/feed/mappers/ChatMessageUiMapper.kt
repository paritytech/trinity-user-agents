package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.mappers

import io.paritytech.polkadotapp.common.utils.mapToSet
import io.paritytech.polkadotapp.common.utils.nullIfEmpty
import io.paritytech.polkadotapp.feature_calls_api.domain.models.ActiveCallState
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomChatMessageRenderer
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Attachment
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageDirection
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageReaction
import io.paritytech.polkadotapp.feature_chats_api.domain.model.MessageRevision
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductsMessageContent
import io.paritytech.polkadotapp.feature_chats_api.domain.model.direction
import io.paritytech.polkadotapp.feature_chats_api.domain.model.isUser
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.EmojiReactionGroup
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.MessagePopUpUiState
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ReactionDetail
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ReplyPreview
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatFailedSend
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ReplyQuotes
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.isPeerLeft
import io.paritytech.polkadotapp.feature_chats_impl.domain.originDisplay.MessageOriginDisplayResolver
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.ChatMenuActionsProvider
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.InputMessageRelation
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.MessagePopUpSelection
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.toUi
import io.paritytech.polkadotapp.feature_chats_impl.presentation.util.CallResolutionContext
import io.paritytech.polkadotapp.feature_chats_impl.presentation.util.buildCallResolutionContext
import io.paritytech.polkadotapp.feature_chats_impl.presentation.util.resolveCallState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.util.toCallPurposeUi
import io.paritytech.polkadotapp.feature_chats_impl.utils.ChatMessageMappingHelper
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.toImmutableList
import kotlinx.collections.immutable.toImmutableSet
import javax.inject.Inject

class ChatMessageUiMapper @Inject constructor(
    private val helper: ChatMessageMappingHelper,
    private val chatMenuActionsProvider: ChatMenuActionsProvider,
) {
    suspend fun map(
        messages: List<ChatMessage>,
        originDisplayResolver: MessageOriginDisplayResolver,
        reactions: Map<ChatMessageId, List<ChatMessageReaction>>,
        revisions: Map<ChatMessageId, MessageRevision>,
        peerSeenOrder: Long,
        reclaimRequestedMessageIds: Set<ChatMessageId>,
        customMessageRenderers: Map<String, CustomChatMessageRenderer<*>> = emptyMap(),
        activeCall: ActiveCallState? = null,
        userInputState: ChatUserInputState,
        reactionSummaries: Map<ChatMessageId, List<ChatMessageUiModel.Reaction>> = emptyMap(),
        replyQuotes: ReplyQuotes = ReplyQuotes.NONE,
    ): ImmutableList<ChatMessageUiModel> {
        // A reply of a room that pages can quote a message outside the loaded messages.
        val messagesById: Map<String, ChatMessage> = replyQuotes.quoted + messages.associateBy { it.id }
        val callContext = buildCallResolutionContext(messages, activeCall)
        val canCall = !userInputState.isPeerLeft()

        return messages.mapNotNull { message ->
            val messageReactions = reactionSummaries[message.id]?.toImmutableList()
                ?: reactions[message.id].orEmpty()
                    .groupBy { it.content.emoji }
                    .map { (emoji, messageReactions) ->
                        ChatMessageUiModel.Reaction(
                            count = messageReactions.size,
                            emoji = emoji,
                            reactedByUser = messageReactions.any { it.origin.isUser() }
                        )
                    }
                    .toImmutableList()

            val revision = revisions[message.id]
            val latestContent = revision?.content ?: message.content
            val isEdited = revision != null

            message.toUi(
                latestContent = latestContent,
                isEdited = isEdited,
                messagesById = messagesById,
                revisions = revisions,
                originDisplayResolver = originDisplayResolver,
                messageReactions = messageReactions,
                customMessageRenderers = customMessageRenderers,
                callContext = callContext,
                canCall = canCall,
                isSeenByPeer = message.isSeenByPeer(peerSeenOrder),
                isReclaimRequested = message.id in reclaimRequestedMessageIds,
                unavailableQuotes = replyQuotes.unavailable,
            )
        }.toImmutableList()
    }

    fun constructPopUpState(
        selection: MessagePopUpSelection,
        reactions: Map<ChatMessageId, List<ChatMessageReaction>>,
        originDisplayResolver: MessageOriginDisplayResolver,
        messages: List<ChatMessageUiModel>,
        userInputState: ChatUserInputState,
        reactionSummaries: Map<ChatMessageId, List<ChatMessageUiModel.Reaction>> = emptyMap(),
        failedSends: Map<ChatMessageId, ChatFailedSend> = emptyMap(),
        deletesUserMessages: Boolean = false,
    ): MessagePopUpUiState? {
        return when (selection.type) {
            MessagePopUpSelection.Type.ACTIONS -> constructActionMenuPopUpState(
                selection.messageId,
                reactions,
                messages,
                userInputState,
                reactionSummaries[selection.messageId],
                failedSends[selection.messageId],
                deletesUserMessages,
            )
            MessagePopUpSelection.Type.REACTION_DETAILS -> constructReactionDetailsPopUpState(selection.messageId, reactions, originDisplayResolver)
        }
    }

    fun createReplyRelationFor(
        message: ChatMessageUiModel,
        originDisplayResolver: MessageOriginDisplayResolver,
    ): InputMessageRelation.Reply? {
        val title = originDisplayResolver.displayOf(message.origin).name

        val content = when (message) {
            is ChatMessageUiModel.Text -> ReplyPreview.Content.Text(message.text)

            is ChatMessageUiModel.ChatRequest -> ReplyPreview.Content.Text(message.welcomeText ?: return null)

            is ChatMessageUiModel.Multimedia -> when (message.type) {
                is ChatMessageUiModel.Multimedia.MultimediaType.Image ->
                    ReplyPreview.Content.Image(thumbnailUri = message.uri, caption = message.text)

                is ChatMessageUiModel.Multimedia.MultimediaType.Video ->
                    ReplyPreview.Content.Video(thumbnailUri = message.uri, caption = message.text)
            }

            is ChatMessageUiModel.File -> ReplyPreview.Content.File(fileName = message.fileName, caption = message.text)

            is ChatMessageUiModel.CoinagePayment -> ReplyPreview.Content.Payment(message.amount, message.direction)

            else -> return null
        }

        return InputMessageRelation.Reply(
            ReplyPreview(
                messageId = message.id,
                title = title,
                content = content
            )
        )
    }

    suspend fun createReplyRelationFor(
        message: ChatMessage,
        originDisplayResolver: MessageOriginDisplayResolver
    ): InputMessageRelation.Reply? {
        val content = message.content.toReplyPreviewContent(message.direction, helper) ?: return null
        val title = originDisplayResolver.displayOf(message.origin).name

        return InputMessageRelation.Reply(
            ReplyPreview(
                messageId = message.id,
                title = title,
                content = content
            )
        )
    }

    private suspend fun ChatMessage.toUi(
        latestContent: ChatMessage.Content,
        isEdited: Boolean,
        messagesById: Map<String, ChatMessage>,
        revisions: Map<ChatMessageId, MessageRevision>,
        originDisplayResolver: MessageOriginDisplayResolver,
        messageReactions: ImmutableList<ChatMessageUiModel.Reaction>,
        customMessageRenderers: Map<String, CustomChatMessageRenderer<*>>,
        callContext: CallResolutionContext,
        canCall: Boolean,
        isSeenByPeer: Boolean,
        isReclaimRequested: Boolean,
        unavailableQuotes: Set<ChatMessageId>,
    ): ChatMessageUiModel? {
        val direction = direction.toUi()
        val status = if (isSeenByPeer) ChatMessageUiModel.Status.SEEN else status.toUi()

        return when (latestContent) {
            is ChatMessage.Content.Text -> mapText(
                message = this,
                content = latestContent,
                isEdited = isEdited,
                direction = direction,
                status = status,
                messagesById = messagesById,
                revisions = revisions,
                originDisplayResolver = originDisplayResolver,
                mappingHelper = helper,
                messageReactions = messageReactions,
                unavailableQuotes = unavailableQuotes,
            )

            is ChatMessage.Content.ContactAdded -> ChatMessageUiModel.ContactAdded(
                id = id,
                timestamp = timestamp,
                direction = direction,
                status = status,
                origin = origin,
            )

            is ChatMessage.Content.RichText -> mapRichText(
                message = this,
                content = latestContent,
                direction = direction,
                status = status,
                messagesById = messagesById,
                revisions = revisions,
                originDisplayResolver = originDisplayResolver,
                mappingHelper = helper,
                messageReactions = messageReactions,
                isEdited = isEdited,
                unavailableQuotes = unavailableQuotes,
            )

            is ChatMessage.Content.CoinagePayment -> {
                val tokenAmount = helper.extractTokenAmount(latestContent)

                ChatMessageUiModel.CoinagePayment(
                    id = id,
                    timestamp = timestamp,
                    direction = direction,
                    status = status,
                    amount = tokenAmount,
                    paymentStatus = helper.mapPaymentStatus(latestContent),
                    isReclaimRequested = isReclaimRequested,
                    origin = origin,
                    reactions = messageReactions
                )
            }

            is ChatMessage.Content.Unsupported -> ChatMessageUiModel.Unsupported(
                id = id,
                timestamp = timestamp,
                direction = direction,
                status = status,
                origin = origin,
            )

            is ChatMessage.Content.CompactionUnavailable -> ChatMessageUiModel.CompactionUnavailable(
                id = id,
                timestamp = timestamp,
                direction = direction,
                status = status,
                origin = origin,
            )

            is ChatMessage.Content.ChatRequest -> mapChatRequest(
                message = this,
                content = latestContent,
                direction = direction,
                status = status,
                messageReactions = messageReactions
            )

            is ChatMessage.Content.ChatAccepted,
            is ChatMessage.Content.DeviceChatAccepted -> ChatMessageUiModel.ChatAccepted(
                id = id,
                timestamp = timestamp,
                direction = direction,
                status = status,
                origin = origin,
                peerUsername = originDisplayResolver.displayOf(origin).name
            )

            is ChatMessage.Content.DataChannelOffer -> ChatMessageUiModel.Call(
                id = id,
                timestamp = timestamp,
                direction = direction,
                status = status,
                origin = origin,
                purpose = latestContent.purpose.toCallPurposeUi(),
                state = resolveCallState(offer = this, callContext = callContext),
                canCall = canCall
            )

            is ChatMessage.Content.LeftChat,
            is ChatMessage.Content.Token,
            is ChatMessage.Content.Reacted,
            is ChatMessage.Content.ReactionRemoved,
            is ChatMessage.Content.DataChannelAnswer,
            is ChatMessage.Content.DataChannelIceCandidate,
            is ChatMessage.Content.DataChannelClosed,
            is ChatMessage.Content.DeviceAdded,
            is ChatMessage.Content.DeviceRemoved,
            is ChatMessage.Content.CompactionCommit,
            is ChatMessage.Content.Edited -> null

            is ChatMessage.Content.Custom<*> -> {
                @Suppress("UNCHECKED_CAST")
                val renderer = customMessageRenderers[latestContent.rendererId] as? CustomChatMessageRenderer<Any?>

                if (renderer != null) {
                    ChatMessageUiModel.Custom(
                        id = id,
                        timestamp = timestamp,
                        direction = direction,
                        status = status,
                        renderer = renderer,
                        origin = origin,
                        content = latestContent.content,
                        chatId = chatId,
                    )
                } else {
                    // Fallback to Unsupported if renderer not found
                    ChatMessageUiModel.Unsupported(
                        id = id,
                        timestamp = timestamp,
                        direction = direction,
                        status = status,
                        origin = origin,
                    )
                }
            }
        }
    }

    private fun constructActionMenuPopUpState(
        messageId: ChatMessageId,
        reactions: Map<ChatMessageId, List<ChatMessageReaction>>,
        messages: List<ChatMessageUiModel>,
        userInputState: ChatUserInputState,
        reactionSummaries: List<ChatMessageUiModel.Reaction>?,
        failedSend: ChatFailedSend?,
        deletesUserMessages: Boolean,
    ): MessagePopUpUiState.ActionMenu? {
        val messageReactions = reactions[messageId].orEmpty()
        val userReactedEmojis = if (reactionSummaries != null) {
            reactionSummaries
                .filter { it.reactedByUser }
                .mapToSet { it.emoji }
                .toImmutableSet()
        } else {
            messageReactions
                .filter { it.origin.isUser() }
                .mapToSet { it.content.emoji }
                .toImmutableSet()
        }

        val message = messages.find { it.id == messageId } ?: return null
        val allowedMenuActions = chatMenuActionsProvider.getMessageActions(message, userInputState, failedSend, deletesUserMessages)

        return MessagePopUpUiState.ActionMenu(
            message = message,
            userReactedEmojis = userReactedEmojis,
            canLeaveReactions = chatMenuActionsProvider.canLeaveMenuReactions(userInputState, failedSend),
            allowedMenuActions = allowedMenuActions.toImmutableList(),
        )
    }
}

private fun ChatMessage.isSeenByPeer(peerSeenOrder: Long): Boolean {
    val sortOrder = sortOrder ?: return false
    val isSentOrDelivered = status == ChatMessage.Status.IS_SENT || status == ChatMessage.Status.IS_DELIVERED

    return origin.isUser() && isSentOrDelivered && sortOrder in 1..peerSeenOrder
}

private fun ChatMessage.Status.toUi(): ChatMessageUiModel.Status {
    return when (this) {
        ChatMessage.Status.PROCESSING,
        ChatMessage.Status.NEW -> ChatMessageUiModel.Status.PENDING

        ChatMessage.Status.IS_SENT -> ChatMessageUiModel.Status.SENT
        ChatMessage.Status.IS_DELIVERED -> ChatMessageUiModel.Status.DELIVERED
        ChatMessage.Status.IS_READ -> ChatMessageUiModel.Status.SEEN
        ChatMessage.Status.DELIVERY_FAILED -> ChatMessageUiModel.Status.FAILED
    }
}

private fun ChatMessageDirection.toUi(): ChatMessageUiModel.Direction {
    return when (this) {
        ChatMessageDirection.OUTGOING -> ChatMessageUiModel.Direction.OUTGOING
        ChatMessageDirection.INCOMING -> ChatMessageUiModel.Direction.INCOMING
    }
}

private suspend fun mapText(
    message: ChatMessage,
    content: ChatMessage.Content.Text,
    isEdited: Boolean,
    direction: ChatMessageUiModel.Direction,
    status: ChatMessageUiModel.Status,
    messagesById: Map<String, ChatMessage>,
    revisions: Map<ChatMessageId, MessageRevision>,
    originDisplayResolver: MessageOriginDisplayResolver,
    mappingHelper: ChatMessageMappingHelper,
    messageReactions: ImmutableList<ChatMessageUiModel.Reaction>,
    unavailableQuotes: Set<ChatMessageId>,
): ChatMessageUiModel.Text {
    val replyPreview = buildReplyPreview(
        message = message,
        allMessages = messagesById,
        unavailableQuotes = unavailableQuotes,
        revisions = revisions,
        originDisplayResolver = originDisplayResolver,
        mappingHelper = mappingHelper
    )

    return ChatMessageUiModel.Text(
        id = message.id,
        timestamp = message.timestamp,
        direction = direction,
        status = status,
        text = content.text,
        replyPreview = replyPreview,
        reactions = messageReactions,
        origin = message.origin,
        isEdited = isEdited
    )
}

private fun mapChatRequest(
    message: ChatMessage,
    content: ChatMessage.Content.ChatRequest,
    direction: ChatMessageUiModel.Direction,
    status: ChatMessageUiModel.Status,
    messageReactions: ImmutableList<ChatMessageUiModel.Reaction>
): ChatMessageUiModel.ChatRequest {
    return ChatMessageUiModel.ChatRequest(
        id = message.id,
        timestamp = message.timestamp,
        direction = direction,
        status = status,
        origin = message.origin,
        welcomeText = content.welcome?.text,
        reactions = messageReactions
    )
}

private suspend fun mapRichText(
    message: ChatMessage,
    content: ChatMessage.Content.RichText,
    direction: ChatMessageUiModel.Direction,
    status: ChatMessageUiModel.Status,
    messagesById: Map<String, ChatMessage>,
    revisions: Map<ChatMessageId, MessageRevision>,
    originDisplayResolver: MessageOriginDisplayResolver,
    mappingHelper: ChatMessageMappingHelper,
    isEdited: Boolean,
    messageReactions: ImmutableList<ChatMessageUiModel.Reaction>,
    unavailableQuotes: Set<ChatMessageId>,
): ChatMessageUiModel? {
    val replyPreview = buildReplyPreview(
        message = message,
        allMessages = messagesById,
        unavailableQuotes = unavailableQuotes,
        revisions = revisions,
        originDisplayResolver = originDisplayResolver,
        mappingHelper = mappingHelper
    )

    return mapAttachmentToUi(
        message = message,
        text = content.text,
        attachment = content.attachments.firstOrNull(),
        direction = direction,
        status = status,
        messageReactions = messageReactions,
        isEdited = isEdited,
        replyPreview = replyPreview
    )
}

private fun mapAttachmentToUi(
    message: ChatMessage,
    text: String?,
    attachment: Attachment?,
    direction: ChatMessageUiModel.Direction,
    status: ChatMessageUiModel.Status,
    messageReactions: ImmutableList<ChatMessageUiModel.Reaction>,
    isEdited: Boolean,
    replyPreview: ReplyPreview?,
): ChatMessageUiModel? {
    // TODO: implement reactions for messages with attachments
    if (attachment == null) {
        val messageText = text ?: return null

        return ChatMessageUiModel.Text(
            id = message.id,
            timestamp = message.timestamp,
            direction = direction,
            status = status,
            text = messageText,
            replyPreview = replyPreview,
            reactions = messageReactions,
            origin = message.origin,
            isEdited = isEdited
        )
    }

    return when (val meta = attachment.meta) {
        is Attachment.Meta.Image -> ChatMessageUiModel.Multimedia(
            id = message.id,
            timestamp = message.timestamp,
            direction = direction,
            status = status,
            uri = attachment.uri,
            text = text,
            replyPreview = replyPreview,
            type = ChatMessageUiModel.Multimedia.MultimediaType.Image(height = meta.height, width = meta.width),
            blurHash = meta.blurHash,
            origin = message.origin,
            reactions = messageReactions,
            isEdited = isEdited
        )

        is Attachment.Meta.Video -> ChatMessageUiModel.Multimedia(
            id = message.id,
            timestamp = message.timestamp,
            direction = direction,
            status = status,
            uri = attachment.uri,
            text = text,
            replyPreview = replyPreview,
            type = ChatMessageUiModel.Multimedia.MultimediaType.Video(kotlin.time.Duration.ZERO),
            blurHash = meta.blurHash,
            origin = message.origin,
            reactions = messageReactions,
            isEdited = isEdited
        )

        is Attachment.Meta.General -> ChatMessageUiModel.File(
            id = message.id,
            timestamp = message.timestamp,
            direction = direction,
            status = status,
            fileName = meta.fileName,
            size = meta.size,
            thumbnailUri = null,
            text = text,
            origin = message.origin,
            uri = attachment.uri ?: return null,
        )
    }
}

private fun constructReactionDetailsPopUpState(
    messageId: ChatMessageId,
    reactions: Map<ChatMessageId, List<ChatMessageReaction>>,
    originDisplayResolver: MessageOriginDisplayResolver
): MessagePopUpUiState.ReactionsDetails {
    val messageReactions = reactions[messageId].orEmpty()

    val groupedReactions = messageReactions
        .groupBy { it.content.emoji }
        .map { (emoji, reactions) ->
            constructEmojiReactionGroup(emoji, reactions, originDisplayResolver)
        }
        .sortedByDescending { it.reactions.size }
        .toImmutableList()

    return MessagePopUpUiState.ReactionsDetails(
        messageId = messageId,
        reactionsByEmoji = groupedReactions,
        totalReactionsCount = messageReactions.size
    )
}

private fun constructEmojiReactionGroup(
    emoji: String,
    reactions: List<ChatMessageReaction>,
    originDisplayResolver: MessageOriginDisplayResolver
): EmojiReactionGroup {
    return EmojiReactionGroup(
        emoji = emoji,
        reactions = reactions
            .sortedByDescending { it.timestamp }
            .map { reaction ->
                val originDisplay = originDisplayResolver.displayOf(reaction.origin)

                ReactionDetail(
                    emoji = emoji,
                    authorName = originDisplay.name,
                    timestamp = reaction.timestamp,
                    isUser = reaction.origin.isUser(),
                    avatarModel = originDisplay.avatar.toUi(forceFresh = false)
                )
            }
            .toImmutableList()
    )
}

/** A quote of a message the product no longer has has no author to name, only that the message is gone. */
private suspend fun buildReplyPreview(
    message: ChatMessage,
    allMessages: Map<String, ChatMessage>,
    unavailableQuotes: Set<ChatMessageId>,
    revisions: Map<ChatMessageId, MessageRevision>,
    originDisplayResolver: MessageOriginDisplayResolver,
    mappingHelper: ChatMessageMappingHelper,
): ReplyPreview? {
    val repliedId = message.replyToMessageId ?: return null
    val repliedMessage = allMessages[repliedId]
        ?: return if (repliedId in unavailableQuotes) {
            ReplyPreview(messageId = repliedId, title = "", content = ReplyPreview.Content.Unavailable)
        } else {
            null
        }

    val revision = revisions[repliedId]
    val content = revision?.content ?: repliedMessage.content

    val previewContent = content.toReplyPreviewContent(repliedMessage.direction, mappingHelper)
        ?: content.customAlt()?.let { ReplyPreview.Content.Text(it) }
        ?: return null
    val title = originDisplayResolver.displayOf(repliedMessage.origin).name

    return ReplyPreview(
        messageId = repliedMessage.id,
        title = title,
        content = previewContent
    )
}

private suspend fun ChatMessage.Content.toReplyPreviewContent(
    direction: ChatMessageDirection,
    mappingHelper: ChatMessageMappingHelper
): ReplyPreview.Content? = when (this) {
    is ChatMessage.Content.Text -> ReplyPreview.Content.Text(text)
    is ChatMessage.Content.ChatRequest -> welcome?.text?.let { ReplyPreview.Content.Text(it) }
    is ChatMessage.Content.RichText -> toReplyPreviewContent()
    is ChatMessage.Content.CoinagePayment -> ReplyPreview.Content.Payment(mappingHelper.extractTokenAmount(this), direction.toUi())

    is ChatMessage.Content.ChatAccepted,
    is ChatMessage.Content.DeviceChatAccepted,
    ChatMessage.Content.ContactAdded,
    is ChatMessage.Content.Custom<*>,
    is ChatMessage.Content.Edited,
    ChatMessage.Content.LeftChat,
    is ChatMessage.Content.Reacted,
    is ChatMessage.Content.ReactionRemoved,
    is ChatMessage.Content.Token,
    is ChatMessage.Content.Unsupported,
    is ChatMessage.Content.DataChannelAnswer,
    is ChatMessage.Content.DataChannelIceCandidate,
    is ChatMessage.Content.DataChannelOffer,
    is ChatMessage.Content.DataChannelClosed,
    is ChatMessage.Content.DeviceAdded,
    is ChatMessage.Content.DeviceRemoved,
    is ChatMessage.Content.CompactionCommit,
    is ChatMessage.Content.CompactionUnavailable -> null
}

/** The one line a product gives its custom message for previews and quotes. */
private fun ChatMessage.Content.customAlt(): String? =
    ((this as? ChatMessage.Content.Custom<*>)?.content?.getOrNull() as? ProductsMessageContent)?.alt

private fun ChatMessage.Content.RichText.toReplyPreviewContent(): ReplyPreview.Content {
    val caption = text.nullIfEmpty()

    return when (val meta = attachments.firstOrNull()?.meta) {
        is Attachment.Meta.Image -> ReplyPreview.Content.Image(
            thumbnailUri = attachments.first().uri,
            caption = caption
        )

        is Attachment.Meta.Video -> ReplyPreview.Content.Video(
            thumbnailUri = attachments.first().uri,
            caption = caption
        )

        is Attachment.Meta.General -> ReplyPreview.Content.File(
            fileName = meta.fileName,
            caption = caption
        )

        null -> ReplyPreview.Content.Text(caption.orEmpty())
    }
}
