package io.paritytech.polkadotapp.feature_chats_impl.domain.interactors

import io.paritytech.polkadotapp.chains.network.binding.Balance
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplySyncedChatStateUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ChatStateSyncUseCase.SettledPayment
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.RemoveContactUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRequestId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatStateForSync
import io.paritytech.polkadotapp.feature_chats_api.domain.model.SyncedMessagePlacement
import io.paritytech.polkadotapp.feature_chats_api.domain.model.isIncoming
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.AlwaysFailCustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageProcessingRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRequestRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatSeenRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactDevicesRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactsRepository
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatEngine
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatMessagePlacement
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatMessageSaveConflictStrategy
import io.paritytech.polkadotapp.feature_chats_impl.domain.chatRequest.decodeRequestWelcome
import io.paritytech.polkadotapp.feature_chats_impl.domain.extension.CoinagePaymentProcessingExtension
import io.paritytech.polkadotapp.feature_chats_impl.domain.identitySigning.IdentitySigningConsentUseCase
import io.paritytech.polkadotapp.feature_chats_impl.domain.seen.DISPLAYABLE_CONTENT_TYPES
import io.paritytech.polkadotapp.feature_chats_impl.domain.seen.findPeerSeenOrder
import io.paritytech.polkadotapp.feature_chats_impl.domain.toChatMessagePlacement
import kotlinx.coroutines.flow.first
import timber.log.Timber
import javax.inject.Inject
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage.Content.CoinagePayment.Status as PaymentStatus

class RealApplySyncedChatStateUseCase @Inject constructor(
    private val contactsRepository: ContactsRepository,
    private val chatRequestRepository: ChatRequestRepository,
    private val addContactUseCase: RealAddContactUseCase,
    private val removeContactUseCase: RemoveContactUseCase,
    private val identitySigningConsent: IdentitySigningConsentUseCase,
    private val contactDevicesRepository: ContactDevicesRepository,
    private val chatMessageRepository: ChatMessageRepository,
    private val chatMessageProcessingRepository: ChatMessageProcessingRepository,
    private val chatSeenRepository: ChatSeenRepository,
    private val chatEngine: ChatEngine,
) : ApplySyncedChatStateUseCase {
    override suspend fun applyBlockStates(states: List<ChatStateForSync.BlockState>) {
        states.forEach { state ->
            val contact = contactsRepository.getContact(state.accountId) ?: return@forEach
            if (contact.isBlocked == state.isBlocked) return@forEach

            contactsRepository.setBlockedFromSync(state.accountId, state.isBlocked)
            if (state.isBlocked) identitySigningConsent.revoke(state.accountId)
        }
    }

    override suspend fun applyIncomingRequests(requests: List<ChatStateForSync.IncomingRequest>, placement: SyncedMessagePlacement) {
        requests.forEach { request ->
            if (isLinkedToContact(request.id, request.peer)) return@forEach

            chatRequestRepository.saveFromSync(
                ChatRequest(
                    welcomeMessageId = request.id,
                    peer = request.peer,
                    timestamp = request.timestamp,
                    direction = ChatRequest.Direction.INCOMING,
                    status = incomingStatus(request.isAccepted),
                    delivery = ChatRequest.Delivery.DeliveredUntracked,
                    encodedContent = request.encodedContent ?: chatRequestRepository.getById(request.id)?.encodedContent,
                )
            )

            if (contactsRepository.getContact(request.peer) == null) return@forEach
            request.encodedContent
                ?.let { decodeRequestWelcome(request.id, it.value) }
                ?.let { saveRequestMessage(request.toRequestMessage(it), placement.toChatMessagePlacement(senderOrder = request.order)) }
        }
    }

    override suspend fun applyIncomingRequestUpdates(updates: List<ChatStateForSync.IncomingRequestUpdate>) {
        updates.forEach { update ->
            val peer = chatRequestRepository.getById(update.id)?.peer ?: return@forEach
            if (isLinkedToContact(update.id, peer)) return@forEach

            chatRequestRepository.updateStatusFromSync(update.id, incomingStatus(update.isAccepted))
        }
    }

    override suspend fun applyOutgoingRequests(requests: List<ChatStateForSync.OutgoingRequest>, placement: SyncedMessagePlacement): Result<Unit> {
        val (accepted, pending) = requests.partition { it.isAccepted }
        accepted.forEach { request ->
            runCancellableCatching { applyAcceptedOutgoingRequest(request, placement) }
                .onFailure { Timber.w(it, "Failed to apply synced accepted outgoing request ${request.id}") }
        }

        return addContactUseCase.addContactsWithPendingRequests(pending)
    }

    override suspend fun applyOutgoingRequestUpdates(updates: List<ChatStateForSync.OutgoingRequestUpdate>, removedAt: Long) {
        updates.filter { it.isCancelled }.forEach { update ->
            val peer = chatRequestRepository.getById(update.id)?.peer ?: return@forEach

            if (isLinkedToContact(update.id, peer)) removeContactUseCase.recordRemoteContactRemoval(peer, removedAt)
        }
    }

    override suspend fun applyContactDevices(changes: List<ChatStateForSync.ContactDeviceChange>) {
        changes.groupBy { it.device.contactAccountId }.forEach { (contactAccountId, contactChanges) ->
            if (contactsRepository.getContact(contactAccountId) == null) return@forEach

            contactChanges.forEach { contactDevicesRepository.applySyncedDevice(it) }
        }
    }

    override suspend fun applySeenStates(states: List<ChatStateForSync.SeenState>) {
        states.forEach { state ->
            if (contactsRepository.getContact(state.contactAccountId) == null) return@forEach

            val chatId = ChatId.fromContact(state.contactAccountId)
            state.peerSeen?.let { applyPeerSeen(chatId, it) }
            state.sentSeen?.let { applySentSeen(chatId, it) }
        }
    }

    private suspend fun applyPeerSeen(chatId: ChatId, mark: ChatStateForSync.SeenMark) {
        val order = chatSeenRepository.findPeerSeenOrder(chatId, mark.messageId, mark.timestamp) ?: return
        chatSeenRepository.raisePeerSeenOrderFromSync(chatId, order)
    }

    private suspend fun applySentSeen(chatId: ChatId, mark: ChatStateForSync.SeenMark) {
        val message = chatSeenRepository.getIncomingMessage(chatId, mark.messageId)
            ?: chatSeenRepository.getNewestIncomingMessageUpToTimestamp(chatId, mark.timestamp, DISPLAYABLE_CONTENT_TYPES)
            ?: return
        chatSeenRepository.raiseLastSentSeenFromSync(chatId, message)
    }

    override suspend fun applySettledPayments(payments: List<SettledPayment>): List<SettledPayment> {
        return payments.filterNot { applySettledPayment(it) }
    }

    private suspend fun applySettledPayment(payment: SettledPayment): Boolean {
        val customContentDecoder = AlwaysFailCustomContentDecoder()
        val message = chatMessageRepository.subscribeMessageById(payment.messageId, customContentDecoder).first() ?: return false
        val content = message.content as? ChatMessage.Content.CoinagePayment ?: return true
        if (content.status.isSettled()) return true

        if (payment.outcome is SettledPayment.Outcome.Reclaimed && message.isIncoming) {
            Timber.w("Synced reclaim outcome for incoming payment ${message.id} ignored")
            return true
        }

        contactsRepository.withTransaction {
            val status = payment.outcome.toPaymentStatus(totalValue = content.totalValue, isIncoming = message.isIncoming)
            chatMessageRepository.updateMessageContent(message.id, content.copy(status = status), customContentDecoder)
            chatMessageProcessingRepository.markMessageProcessedFromSync(
                extensionId = CoinagePaymentProcessingExtension.ID,
                messageId = message.id,
                chatId = message.chatId,
            )
        }
        return true
    }

    private suspend fun applyAcceptedOutgoingRequest(request: ChatStateForSync.OutgoingRequest, placement: SyncedMessagePlacement) {
        if (isLinkedToContact(request.id, request.peer)) return
        if (contactsRepository.getContact(request.peer) == null) return

        chatRequestRepository.saveFromSync(
            ChatRequest(
                welcomeMessageId = request.id,
                peer = request.peer,
                timestamp = request.timestamp,
                direction = ChatRequest.Direction.OUTGOING,
                status = ChatRequest.Status.ACCEPTED,
                delivery = ChatRequest.Delivery.DeliveredUntracked,
                encodedContent = null,
            )
        )
        decodeRequestWelcome(request.id, request.encodedContent)
            ?.let { saveRequestMessage(request.toRequestMessage(it), placement.toChatMessagePlacement(senderOrder = request.order)) }
    }

    private suspend fun saveRequestMessage(message: ChatMessage, placement: ChatMessagePlacement) {
        chatEngine.saveMessage(
            message,
            onConflict = ChatMessageSaveConflictStrategy.IGNORE,
            placement = placement,
            isFromSync = true,
        )
    }

    private fun ChatStateForSync.IncomingRequest.toRequestMessage(welcome: ChatMessage.Content.RichText): ChatMessage {
        return ChatMessage(
            id = id,
            chatId = ChatId.fromContact(peer),
            timestamp = timestamp,
            origin = ChatMessageOrigin.Contact(peer),
            content = ChatMessage.Content.ChatRequest(welcome),
            status = ChatMessage.Status.IS_READ,
            sortOrder = null,
        )
    }

    private fun ChatStateForSync.OutgoingRequest.toRequestMessage(welcome: ChatMessage.Content.RichText): ChatMessage {
        return ChatMessage(
            id = id,
            chatId = ChatId.fromContact(peer),
            timestamp = timestamp,
            origin = ChatMessageOrigin.User,
            content = ChatMessage.Content.ChatRequest(welcome),
            status = ChatMessage.Status.IS_READ,
            sortOrder = null,
        )
    }

    private suspend fun isLinkedToContact(requestId: ChatRequestId, peer: AccountId): Boolean {
        return contactsRepository.getContact(peer)?.pendingChatRequestId == requestId
    }

    private fun incomingStatus(isAccepted: Boolean): ChatRequest.Status {
        return if (isAccepted) ChatRequest.Status.ACCEPTED else ChatRequest.Status.DECLINED
    }

    private fun PaymentStatus.isSettled(): Boolean = when (this) {
        is PaymentStatus.Transferred, PaymentStatus.FailedDetection, PaymentStatus.FailedTransfer, is PaymentStatus.Reclaimed -> true
        PaymentStatus.Detecting,
        is PaymentStatus.Detected,
        is PaymentStatus.PartiallyClaimed,
        PaymentStatus.ClaimWindowExpired,
        PaymentStatus.Reclaiming,
        PaymentStatus.ReclaimFailed -> false
    }

    private fun SettledPayment.Outcome.toPaymentStatus(totalValue: Balance, isIncoming: Boolean): PaymentStatus = when (this) {
        is SettledPayment.Outcome.Claimed -> PaymentStatus.Transferred(partial ?: totalValue)
        SettledPayment.Outcome.Failed -> if (isIncoming) PaymentStatus.FailedTransfer else PaymentStatus.FailedDetection
        is SettledPayment.Outcome.Reclaimed -> PaymentStatus.Reclaimed(amount)
    }
}
