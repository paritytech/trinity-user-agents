package io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat

import android.os.Parcelable
import androidx.lifecycle.SavedStateHandle
import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.stateInBackground
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatFeedPayload
import io.paritytech.polkadotapp.feature_chats_impl.ChatsRouter
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.Chat
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ShareSessionId
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.SharedMedia
import io.paritytech.polkadotapp.feature_chats_impl.domain.shareToChat.ShareToChatInteractor
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.ShareRecipientsUiState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.ShareSendOutcome
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.ShareToChatUiState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.buildConfirmationUiState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.toRecipientsUiState
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.parcelize.Parcelize
import javax.inject.Inject

@HiltViewModel
class ShareToChatViewModel @Inject constructor(
    private val savedStateHandle: SavedStateHandle,
    private val interactor: ShareToChatInteractor,
    private val router: ChatsRouter,
) : BaseViewModel(), ShareToChatContract {
    private val payload: ShareToChatPayload = savedStateHandle.getPayload()
    private val sessionId = ShareSessionId(payload.sessionId)

    private val query = MutableStateFlow("")
    private val selectedChatId = MutableStateFlow<ChatId?>(null)
    private val isConfirmationVisible = MutableStateFlow(false)
    private val isSending = MutableStateFlow(false)
    private val sendOutcomes = MutableStateFlow(savedStateHandle.restoreSentMedia())

    private val eligibleChats: StateFlow<List<Chat>?> = interactor.subscribeEligibleChats()
        .stateInBackground(initialValue = null)

    // Eager and held for the screen's lifetime, so a resubscribing screen does not copy every file again.
    private val stagedMedia: StateFlow<List<SharedMedia>> = interactor.stageMedia(
        sessionId = sessionId,
        sources = payload.sources,
        declaredMimeType = payload.declaredMimeType,
    )
        .stateIn(this, SharingStarted.Eagerly, emptyList())

    private val selectedChat: Flow<Chat?> = combine(selectedChatId, eligibleChats) { chatId, chats ->
        chats?.find { it.id == chatId }
    }

    private val canSelectedChatReceiveMedia: Flow<Boolean?> = selectedChatId.flatMapLatest { chatId ->
        if (chatId == null) {
            flowOf(null)
        } else {
            interactor.observeCanReceiveMedia(chatId)
                .map<Boolean, Boolean?> { it }
                .onStart { emit(null) }
        }
    }

    private val selectedChatOutcomes: Flow<Map<Int, ShareSendOutcome>> = combine(selectedChatId, sendOutcomes) { chatId, outcomes ->
        outcomes[chatId].orEmpty()
    }

    private val recipients: Flow<ShareRecipientsUiState> = combine(eligibleChats, query) { chats, currentQuery ->
        chats.toRecipientsUiState(currentQuery)
    }

    private val confirmation = combine(
        selectedChat,
        stagedMedia,
        selectedChatOutcomes,
        isSending,
        canSelectedChatReceiveMedia,
    ) { chat, staged, outcomes, sending, canReceiveMedia ->
        chat?.let {
            buildConfirmationUiState(
                recipient = it,
                sources = payload.sources,
                staged = staged,
                outcomes = outcomes,
                isSending = sending,
                canReceiveMedia = canReceiveMedia,
            )
        }
    }

    override val state: StateFlow<ShareToChatUiState> = combine(
        query,
        recipients,
        confirmation,
        isConfirmationVisible,
        isSending,
    ) { currentQuery, recipientsState, confirmationState, confirmationVisible, sending ->
        ShareToChatUiState(
            query = currentQuery,
            recipients = recipientsState,
            confirmation = confirmationState,
            isConfirmationVisible = confirmationVisible && confirmationState != null,
            isSending = sending,
        )
    }
        .stateInBackground(initialValue = InitialShareToChatUiState)

    override fun onQueryChanged(value: String) {
        query.value = value
    }

    override fun onRecipientClick(chatId: ChatId) {
        if (isSending.value) return

        selectedChatId.value = chatId
        isConfirmationVisible.value = true
    }

    override fun onDismissConfirmation() {
        isConfirmationVisible.value = false
    }

    override fun onSendClick() {
        val chatId = selectedChatId.value ?: return
        if (isSending.value) return

        isSending.value = true

        launchUnit {
            sendUnsentMedia(chatId)

            val anyFailed = ShareSendOutcome.FAILED in sendOutcomes.value[chatId].orEmpty().values
            if (anyFailed) {
                isSending.value = false
                isConfirmationVisible.value = true
            } else {
                interactor.discard(sessionId)
                router.openChatFeed(ChatFeedPayload.existingChat(chatId))
                isSending.value = false
            }
        }
    }

    override fun onCancelClick() {
        onBackClick()
    }

    override fun onBackClick() {
        if (isSending.value) return

        launchUnit {
            interactor.discard(sessionId)
            router.back()
        }
    }

    private suspend fun sendUnsentMedia(chatId: ChatId) {
        stagedMedia.value.forEachIndexed { position, media ->
            val alreadySent = sendOutcomes.value[chatId]?.get(position) == ShareSendOutcome.SENT
            if (media !is SharedMedia.Ready || alreadySent) return@forEachIndexed

            setOutcome(chatId, position, ShareSendOutcome.SENDING)

            val outcome = interactor.send(chatId, sessionId, media)
                .logFailure("ShareToChat.send")
                .fold(onSuccess = { ShareSendOutcome.SENT }, onFailure = { ShareSendOutcome.FAILED })

            setOutcome(chatId, position, outcome)
            if (outcome == ShareSendOutcome.SENT) savedStateHandle.saveSentMedia(chatId, position)
        }
    }

    private fun setOutcome(chatId: ChatId, position: Int, outcome: ShareSendOutcome) {
        sendOutcomes.update { all ->
            val chatOutcomes = all[chatId].orEmpty() + (position to outcome)
            all + (chatId to chatOutcomes)
        }
    }
}

private val InitialShareToChatUiState = ShareToChatUiState(
    query = "",
    recipients = ShareRecipientsUiState.Loading,
    confirmation = null,
    isConfirmationVisible = false,
    isSending = false,
)

private const val SENT_MEDIA_KEY = "ShareToChatViewModel.sentMedia"

// Saved with the screen, so a process the system recreated does not send the same items again.
@Parcelize
internal class SentSharedMedia(val chatId: ByteArray, val position: Int) : Parcelable

private fun SavedStateHandle.saveSentMedia(chatId: ChatId, position: Int) {
    val sent = get<ArrayList<SentSharedMedia>>(SENT_MEDIA_KEY).orEmpty()
    set(SENT_MEDIA_KEY, ArrayList(sent + SentSharedMedia(chatId.value.value, position)))
}

private fun SavedStateHandle.restoreSentMedia(): Map<ChatId, Map<Int, ShareSendOutcome>> {
    return get<ArrayList<SentSharedMedia>>(SENT_MEDIA_KEY).orEmpty()
        .groupBy(keySelector = { ChatId.fromRawValue(it.chatId) }, valueTransform = { it.position })
        .mapValues { (_, positions) -> positions.associateWith { ShareSendOutcome.SENT } }
}
