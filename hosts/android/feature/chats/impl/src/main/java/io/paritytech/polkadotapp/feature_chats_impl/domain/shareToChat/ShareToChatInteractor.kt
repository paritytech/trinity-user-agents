package io.paritytech.polkadotapp.feature_chats_impl.domain.shareToChat

import android.net.Uri
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.inBackground
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.OpenChatRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.model.contactOrNull
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactsRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.subscribeContactsWithChatRequestsByContactId
import io.paritytech.polkadotapp.feature_chats_impl.data.storage.SharedMediaStorage
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.Chat
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ShareSessionId
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.SharedMedia
import io.paritytech.polkadotapp.feature_chats_impl.domain.usecase.SendAttachmentMessageUseCase
import io.paritytech.polkadotapp.feature_chats_impl.domain.usecase.SubscribeActiveChatsUseCase
import io.paritytech.polkadotapp.feature_chats_impl.domain.usecase.SubscribeUserInputStateUseCase
import io.paritytech.polkadotapp.feature_chats_impl.domain.usecase.blockingInputState
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.asFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.runningFold
import javax.inject.Inject

interface ShareToChatInteractor {
    context(scope: ComputationalScope)
    fun subscribeEligibleChats(): Flow<List<Chat>>

    fun observeCanReceiveMedia(chatId: ChatId): Flow<Boolean>

    fun stageMedia(sessionId: ShareSessionId, sources: List<Uri>, declaredMimeType: String?): Flow<List<SharedMedia>>

    suspend fun send(chatId: ChatId, sessionId: ShareSessionId, media: SharedMedia.Ready): Result<Unit>

    suspend fun discard(sessionId: ShareSessionId)
}

class RealShareToChatInteractor @Inject constructor(
    private val subscribeActiveChats: SubscribeActiveChatsUseCase,
    private val subscribeUserInputState: SubscribeUserInputStateUseCase,
    private val sendAttachmentMessage: SendAttachmentMessageUseCase,
    private val contactsRepository: ContactsRepository,
    private val sharedMediaStorage: SharedMediaStorage,
) : ShareToChatInteractor {
    // The coarse rule for the list; the chosen chat is re-checked with observeCanReceiveMedia, which also covers consent.
    context(scope: ComputationalScope)
    override fun subscribeEligibleChats(): Flow<List<Chat>> = combine(
        subscribeActiveChats(),
        contactsRepository.subscribeContactsWithChatRequestsByContactId(),
    ) { chats, contactsById ->
        chats.filter { chat ->
            val contact = chat.id.contactOrNull()?.let { contactsById[it.contactAccountId] }
            contact != null && contact.blockingInputState() == null
        }
    }.inBackground()

    override fun observeCanReceiveMedia(chatId: ChatId): Flow<Boolean> {
        return subscribeUserInputState(OpenChatRequest.ExistingChat(chatId))
            .map { it is ChatUserInputState.SendMessage && it.attachmentsSupported }
            .inBackground()
    }

    override fun stageMedia(sessionId: ShareSessionId, sources: List<Uri>, declaredMimeType: String?): Flow<List<SharedMedia>> {
        return sources.withIndex().asFlow()
            .runningFold(emptyList<SharedMedia>()) { staged, (position, source) ->
                staged + sharedMediaStorage.stage(sessionId, position, source, declaredMimeType)
            }
            .onStart { sharedMediaStorage.discardOtherSessions(sessionId) }
    }

    override suspend fun send(chatId: ChatId, sessionId: ShareSessionId, media: SharedMedia.Ready): Result<Unit> {
        return sharedMediaStorage.claim(sessionId, media)
            .flatMap { localUri ->
                sendAttachmentMessage(
                    chatId = chatId,
                    localUri = localUri,
                    mimeType = media.mimeType,
                    fileSize = media.size,
                    text = null,
                    replyToMessageId = null,
                )
            }
    }

    override suspend fun discard(sessionId: ShareSessionId) {
        sharedMediaStorage.discard(sessionId)
    }
}
