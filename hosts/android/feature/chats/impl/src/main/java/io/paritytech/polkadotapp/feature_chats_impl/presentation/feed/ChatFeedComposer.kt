package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed

import io.paritytech.polkadotapp.common.presentation.ui.errors.PresentationThrowable
import io.paritytech.polkadotapp.common.presentation.ui.errors.UnexpectedPresentationError
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_chats_api.domain.model.OpenChatRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.model.computeChatId
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MessageNotSentError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MessageOutcomeUnknownError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MessageRefusedError
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.QuotedMessageUnavailableError
import io.paritytech.polkadotapp.feature_chats_impl.domain.interactors.ChatFeedInteractor
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.error.MessageNotSentPresentationError
import io.paritytech.polkadotapp.feature_chats_impl.presentation.error.MessageUnconfirmedPresentationError
import io.paritytech.polkadotapp.feature_chats_impl.presentation.error.QuotedMessageUnavailablePresentationError
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatSendMessageInputState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.InputMessageRelation
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.isNotNone
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import timber.log.Timber
import uniffi.truapi.ChatStoreException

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
                } catch (error: MessageNotSentError) {
                    restoreUnsent(text, relation)
                    showError(MessageNotSentPresentationError(error))
                } catch (error: MessageRefusedError) {
                    // The refusal notice already told the user.
                    restoreUnsent(text, relation)
                } catch (error: MessageOutcomeUnknownError) {
                    // The product may have taken it, so the text does not come back to send again.
                    showError(MessageUnconfirmedPresentationError(error))
                } catch (error: ChatStoreException) {
                    // The store may have kept the message, so the text does not come back to send again.
                    showError(UnexpectedPresentationError(error))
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

    // The input was cleared before the send failed, so what the user entered since is newer and is kept whole.
    // The text comes back only to an input without a reply or edit, or with its own reply or edit to an
    // untouched input, so it never joins or becomes a different message.
    private fun restoreUnsent(text: String, relation: InputMessageRelation = InputMessageRelation.None) {
        input.update { current ->
            when {
                current == ChatSendMessageInputState() -> ChatSendMessageInputState(text.take(MAX_CHAT_MESSAGE_LENGTH), relation)
                relation.isNotNone() || current.relation.isNotNone() -> current
                else -> current.copy(inputMessage = prependUnsent(text, current.inputMessage))
            }
        }
    }

    private fun prependUnsent(text: String, typedSince: String): String {
        val room = MAX_CHAT_MESSAGE_LENGTH - typedSince.length - 1
        return when {
            typedSince.isEmpty() -> text.take(MAX_CHAT_MESSAGE_LENGTH)
            room > 0 -> text.take(room) + "\n" + typedSince
            else -> typedSince
        }
    }
}
