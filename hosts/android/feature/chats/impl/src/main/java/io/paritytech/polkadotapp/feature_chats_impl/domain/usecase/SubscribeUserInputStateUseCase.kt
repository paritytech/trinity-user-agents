package io.paritytech.polkadotapp.feature_chats_impl.domain.usecase

import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatVariant
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Contact
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ContactWithChatRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.model.OpenChatRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.model.isIncoming
import io.paritytech.polkadotapp.feature_chats_api.domain.model.isOutgoing
import io.paritytech.polkadotapp.feature_chats_api.domain.model.userDeclinedIncomingRequest
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRequestRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactsRepository
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatEngine
import io.paritytech.polkadotapp.feature_chats_impl.domain.identitySigning.IdentitySigningConsent
import io.paritytech.polkadotapp.feature_chats_impl.domain.identitySigning.IdentitySigningConsentUseCase
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.scan
import javax.inject.Inject

private class ContactSnapshot(val current: ContactWithChatRequest?, val lastKnown: ContactWithChatRequest?)

class SubscribeUserInputStateUseCase @Inject constructor(
    private val chatEngine: ChatEngine,
    private val contactsRepository: ContactsRepository,
    private val chatRequestRepository: ChatRequestRepository,
    private val identitySigningConsent: IdentitySigningConsentUseCase,
) {
    operator fun invoke(request: OpenChatRequest): Flow<ChatUserInputState> {
        return when (request) {
            is OpenChatRequest.ExistingChat -> subscribeForChat(request.chatId)

            is OpenChatRequest.StartChatWithContact -> subscribeForContact(request.contactAccountId)
        }
    }

    private fun subscribeForChat(chatId: ChatId): Flow<ChatUserInputState> {
        return when (val variant = chatId.chatVariant()) {
            is ChatVariant.Extension -> chatEngine.subscribeUserInputStateChat(chatId)
            is ChatVariant.Contact -> subscribeForContact(variant.contactAccountId)
        }
    }

    private fun subscribeForContact(contactId: AccountId): Flow<ChatUserInputState> {
        return combine(
            subscribeContactWithLastKnown(contactId),
            identitySigningConsent.subscribe(contactId),
        ) { contactSnapshot, consent ->
            val contactWithRequest = contactSnapshot.current
            val lastKnown = contactSnapshot.lastKnown

            when {
                contactWithRequest == null -> if (lastKnown == null) ChatUserInputState.SendChatRequest else removedContactInputState(lastKnown)

                consent == IdentitySigningConsent.REQUESTED -> ChatUserInputState.IdentitySigningConsentRequired

                else -> contactWithRequest.blockingInputState() ?: ChatUserInputState.SendMessage(
                    paymentState = contactWithRequest.contact.constructUserInputStatePayment(),
                    attachmentsSupported = true
                )
            }
        }
    }

    private fun subscribeContactWithLastKnown(contactId: AccountId): Flow<ContactSnapshot> {
        return contactsRepository.subscribeContactWithChatRequest(contactId)
            .scan(ContactSnapshot(current = null, lastKnown = null)) { previous, current ->
                ContactSnapshot(current = current, lastKnown = current ?: previous.lastKnown)
            }
            .drop(1)
    }

    private suspend fun removedContactInputState(lastKnown: ContactWithChatRequest): ChatUserInputState {
        val incomingRequest = lastKnown.pendingChatRequest?.takeIf { it.isIncoming() } ?: return ChatUserInputState.ChatRemoved
        val cancelled = chatRequestRepository.getById(incomingRequest.id)?.status == ChatRequest.Status.CANCELLED

        return if (cancelled) ChatUserInputState.ChatRequestCancelled else ChatUserInputState.ChatRemoved
    }

    private fun Contact.constructUserInputStatePayment(): ChatUserInputState.SendMessage.Payment {
        val paymentAvailable = chatEngine.findOriginConfiguration(origin)?.paymentAvailable() ?: true
        return if (paymentAvailable) {
            ChatUserInputState.SendMessage.Payment.Available(accountId)
        } else {
            ChatUserInputState.SendMessage.Payment.NotAvailable
        }
    }
}

internal fun ContactWithChatRequest.blockingInputState(): ChatUserInputState? {
    val request = pendingChatRequest

    return when {
        request != null && request.isOutgoing() -> ChatUserInputState.WaitChatRequestApproval

        request != null && request.userDeclinedIncomingRequest() -> ChatUserInputState.UserDeclinedChatRequest

        request != null -> ChatUserInputState.AcceptChatRequest

        contact.isBlocked -> ChatUserInputState.UnblockUser

        contact.isPeerLeft -> ChatUserInputState.PeerLeft

        else -> null
    }
}
