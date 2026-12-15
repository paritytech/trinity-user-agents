package io.paritytech.polkadotapp.feature_chats_impl.domain.interactors

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.encodeToByteArray
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ChatStateSyncUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatStateForSync
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Contact
import io.paritytech.polkadotapp.feature_chats_api.domain.model.isIncoming
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRequestRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactDevicesRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactsRepository
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatEngine
import io.paritytech.polkadotapp.feature_chats_impl.domain.chatRequest.OutgoingChatRequestService
import io.paritytech.polkadotapp.feature_chats_impl.domain.chatRequest.delivery.ChatRequestPayloadLoader
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.merge
import timber.log.Timber
import javax.inject.Inject
import kotlin.time.Instant

class RealChatStateSyncUseCase @Inject constructor(
    private val contactsRepository: ContactsRepository,
    private val chatRequestRepository: ChatRequestRepository,
    private val payloadLoader: ChatRequestPayloadLoader,
    private val outgoingChatRequestService: OutgoingChatRequestService,
    private val contactDevicesRepository: ContactDevicesRepository,
    private val chatEngine: ChatEngine,
) : ChatStateSyncUseCase {
    override suspend fun getChatState(changedAfter: Instant?): ChatStateForSync {
        val requests = if (changedAfter == null) chatRequestRepository.getAll() else chatRequestRepository.getStatusChangedAfter(changedAfter)
        val (incoming, outgoing) = requests.partition { it.isIncoming() }
        val pendingOutgoing = outgoing.mapNotNull { request -> linkedContactOf(request)?.let { request to it } }
        val pendingOutgoingIds = pendingOutgoing.map { (request, _) -> request.id }.toSet()
        val (acceptedOutgoing, notAcceptedOutgoing) = outgoing.filter { it.id !in pendingOutgoingIds }
            .partition { it.status == ChatRequest.Status.ACCEPTED }

        return ChatStateForSync(
            blockStates = blockStates(changedAfter),
            processedIncomingRequests = incoming.mapNotNull { toProcessedIncomingRequest(it) },
            outgoingRequests = pendingOutgoing.mapNotNull { (request, contact) -> toPendingOutgoingRequest(request, contact) } +
                acceptedOutgoing.mapNotNull { toAcceptedOutgoingRequest(it) },
            outgoingRequestUpdates = if (changedAfter == null) emptyList() else notAcceptedOutgoing.map { it.toCancelledRequestUpdate() },
            contactDevices = contactDevicesRepository.getDevicesForSync(changedAfter),
        )
    }

    override fun observeChatStateChanges(): Flow<Unit> {
        return merge(chatRequestRepository.observeStatusChanges(), contactDevicesRepository.observeLocalUpdates())
    }

    private suspend fun blockStates(changedAfter: Instant?): List<ChatStateForSync.BlockState> {
        val contacts = if (changedAfter == null) contactsRepository.getBlockedContacts() else contactsRepository.getBlockChangedAfter(changedAfter)
        return contacts.map { ChatStateForSync.BlockState(it.accountId, it.isBlocked) }
    }

    private suspend fun linkedContactOf(request: ChatRequest): Contact? {
        val peer = request.peer ?: return null
        return contactsRepository.getContact(peer)?.takeIf { it.pendingChatRequestId == request.id }
    }

    private suspend fun toPendingOutgoingRequest(request: ChatRequest, contact: Contact): ChatStateForSync.OutgoingRequest? {
        val order = requestMessageOf(contact.accountId, request)?.sortOrder ?: NO_REQUEST_MESSAGE_ORDER
        return toOutgoingRequest(request, contact, isAccepted = false, order = order)
    }

    private suspend fun toAcceptedOutgoingRequest(request: ChatRequest): ChatStateForSync.OutgoingRequest? {
        val peer = request.peer ?: return null
        val contact = contactsRepository.getContact(peer) ?: return null
        val message = requestMessageOf(peer, request) ?: return null

        return toOutgoingRequest(request, contact, isAccepted = true, order = message.sortOrder ?: NO_REQUEST_MESSAGE_ORDER)
    }

    private suspend fun toOutgoingRequest(
        request: ChatRequest,
        contact: Contact,
        isAccepted: Boolean,
        order: Long,
    ): ChatStateForSync.OutgoingRequest? {
        return payloadLoader.load(contact, request)
            .flatMap { outgoingChatRequestService.composeRequestContent(it) }
            .onFailure { Timber.w(it, "Failed to compose outgoing request ${request.id} for sync") }
            .getOrNull()
            ?.let { content ->
                ChatStateForSync.OutgoingRequest(
                    id = request.id,
                    peer = contact.accountId,
                    timestamp = request.timestamp,
                    isAccepted = isAccepted,
                    encodedContent = BinaryScale.encodeToByteArray(content),
                    order = order,
                )
            }
    }

    private suspend fun toProcessedIncomingRequest(request: ChatRequest): ChatStateForSync.IncomingRequest? {
        val peer = request.peer ?: return null
        if (request.status == ChatRequest.Status.PENDING) return null
        val isAccepted = request.status == ChatRequest.Status.ACCEPTED

        return ChatStateForSync.IncomingRequest(
            id = request.id,
            peer = peer,
            timestamp = request.timestamp,
            isAccepted = isAccepted,
            encodedContent = request.encodedContent.takeIf { isAccepted },
            order = requestMessageOf(peer, request)?.sortOrder ?: NO_REQUEST_MESSAGE_ORDER,
        )
    }

    private suspend fun requestMessageOf(peer: AccountId, request: ChatRequest): ChatMessage? {
        return chatEngine.getMessageById(ChatId.fromContact(peer), request.id)
    }

    private fun ChatRequest.toCancelledRequestUpdate(): ChatStateForSync.OutgoingRequestUpdate {
        return ChatStateForSync.OutgoingRequestUpdate(id, isCancelled = true)
    }

    private companion object {
        const val NO_REQUEST_MESSAGE_ORDER = 0L
    }
}
