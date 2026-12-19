package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed

import io.paritytech.polkadotapp.common.presentation.ui.errors.PresentationThrowable
import io.paritytech.polkadotapp.common.presentation.ui.errors.UnexpectedPresentationError
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_chats_api.domain.model.OpenChatRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.model.computeChatId
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.QuotedMessageUnavailableError
import io.paritytech.polkadotapp.feature_chats_impl.domain.interactors.ChatFeedInteractor
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.error.QuotedMessageUnavailablePresentationError
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatSendMessageInputState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.InputMessageRelation
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.isNotNone
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import timber.log.Timber

private const val MAX_CHAT_MESSAGE_LENGTH = 500

internal class ChatFeedComposer(
    private val openChatRequest: OpenChatRequest,
    private val interactor: ChatFeedInteractor,
    private val input: MutableStateFlow<ChatSendMessageInputState>,
    private val showError: (PresentationThrowable) -> Unit,
) {
    private val chatId = openChatRequest.computeChatId()

    fun updateInput(message: String) {
        input.update { it.copy(inputMessage = message.take(MAX_CHAT_MESSAGE_LENGTH)) }
    }

    fun clear() {
        input.value = ChatSendMessageInputState()
    }

    suspend fun send(inputType: ChatUserInputState, text: String, relation: InputMessageRelation) {
        when (inputType) {
            ChatUserInputState.SendChatRequest -> {
                if (relation.isNotNone()) {
                    Timber.w("Unexpected input relation for chat request. It will be ignored")
                }
                sendChatRequest(text)
            }

            is ChatUserInputState.SendMessage -> {
                clear()
                try {
                    sendMessageToActiveChat(text, relation)
                } catch (error: QuotedMessageUnavailableError) {
                    restoreUnsent(text)
                    showError(QuotedMessageUnavailablePresentationError(error))
                }
            }

            ChatUserInputState.AcceptChatRequest,
            ChatUserInputState.UnblockUser,
            ChatUserInputState.IdentitySigningConsentRequired,
            ChatUserInputState.Nothing,
            is ChatUserInputState.ExtensionCard,
            ChatUserInputState.PeerLeft,
            ChatUserInputState.ReadOnlyHistory,
            ChatUserInputState.ChatRequestCancelled,
            ChatUserInputState.ChatRemoved,
            ChatUserInputState.UserDeclinedChatRequest,
            ChatUserInputState.WaitChatRequestApproval -> Timber.w("Unexpected chat input state received: $inputType")
        }
    }

    private suspend fun sendChatRequest(welcomeText: String) {
        if (openChatRequest !is OpenChatRequest.StartChatWithContact) {
            Timber.e("Expected open chat request to be StartChatWithContact, but got: $openChatRequest")
            return
        }

        clear()
        interactor.sendContactRequest(openChatRequest, welcomeText)
            .logFailure("Failed to send contact request")
            .onFailure { showError(UnexpectedPresentationError(it)) }
    }

    private suspend fun sendMessageToActiveChat(text: String, relation: InputMessageRelation) {
        when (relation) {
            is InputMessageRelation.Edit -> {
                if (text != relation.originalText) {
                    interactor.sendEdit(chatId, relation.messageId, text)
                }
            }

            is InputMessageRelation.Reply -> interactor.sendTextMessage(chatId, text, relation.preview.messageId)
            InputMessageRelation.None -> interactor.sendTextMessage(chatId, text, replyToMessageId = null)
        }
    }

    // The input was cleared before the send failed, so text typed since then is newer and is kept whole.
    private fun restoreUnsent(text: String) {
        input.update { current ->
            val typedSince = current.inputMessage
            val room = MAX_CHAT_MESSAGE_LENGTH - typedSince.length - 1
            val restored = when {
                typedSince.isEmpty() -> text.take(MAX_CHAT_MESSAGE_LENGTH)
                room > 0 -> text.take(room) + "\n" + typedSince
                else -> typedSince
            }
            current.copy(inputMessage = restored)
        }
    }
}
