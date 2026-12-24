package io.paritytech.polkadotapp.feature_chats_impl.domain.chatRequest

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.encodeToByteArray
import io.paritytech.polkadotapp.common.data.os.OperatingSystem
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.CurrentTimeContext
import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.domain.model.X25519PublicKey
import io.paritytech.polkadotapp.common.domain.model.scale.toDomain
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.domain.model.SharedSecretDerivationDomain
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRequestId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Contact
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ContactDevice
import io.paritytech.polkadotapp.feature_chats_api.domain.model.pendingChatRequestIdOrThrow
import io.paritytech.polkadotapp.feature_chats_api.domain.usecase.DeleteRoomUseCase
import io.paritytech.polkadotapp.feature_chats_impl.data.chatRequest.signerAccountId
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatAcceptanceRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRequestRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRoomRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactDevicesRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ContactsRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.getByIdOrThrow
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatEngine
import io.paritytech.polkadotapp.feature_chats_impl.domain.chatRequest.acceptance.ChatAcceptance
import io.paritytech.polkadotapp.feature_chats_impl.domain.usecase.GetChatPeerContactDataUseCase
import io.paritytech.polkadotapp.feature_chats_impl.domain.usecase.requirePeer
import io.paritytech.polkadotapp.feature_chats_transport_protocol.scale.RichTextContent
import io.paritytech.polkadotapp.feature_chats_transport_protocol.scale.TokenContent
import io.paritytech.polkadotapp.feature_chats_transport_protocol.scale.TokenPlatform
import io.paritytech.polkadotapp.feature_chats_transport_protocol.scale.VersionedRequestContent
import io.paritytech.polkadotapp.feature_statement_store_api.domain.OurDeviceKeypairProvider
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.DeviceInfo
import timber.log.Timber
import javax.inject.Inject
import javax.inject.Singleton

/**
 * Incoming chat request with all necessary data for processing.
 */
data class IncomingChatRequestData(
    val request: IncomingChatRequestStatement.Request,
    val ourMetaAccountId: Long,
    val derivationDomain: SharedSecretDerivationDomain,
)

/**
 * Resolves the sender's user-identity sr25519 accountId from a decrypted chat
 * request. For V1 single-device, the inner proof is signed by the identity
 * itself, so the proof signer IS the user identity. For V2 multi-device, the
 * inner proof is signed by the sender's per-device sr25519 (which is never
 * registered in `Resources.Consumers` on chain); the owning user identity is
 * carried separately in the request body as `RequestContentV2.identityAccountId`,
 * and that is what contact resolution + chain lookups must use.
 */
private fun IncomingChatRequestStatement.Request.peerIdentityAccountId(): AccountId =
    when (val content = content) {
        is VersionedRequestContent.V1 -> proof.signerAccountId()
        is VersionedRequestContent.V2 -> content.content.identityProof.identityAccountId.toDataByteArray()
    }

/**
 * Result of processing an incoming chat request.
 */
sealed class IncomingRequestProcessingResult {
    /** Request was ignored (e.g., already exists with same or newer timestamp) */
    sealed class Ignored : IncomingRequestProcessingResult() {
        data object ChatRequestAlreadyProcessed : Ignored()

        data object RequestAlreadyCancelled : Ignored()

        data object SenderBlocked : Ignored()
    }

    /** New contact and request were created */
    data class NewContactCreated(val contact: Contact, val request: ChatRequest) : IncomingRequestProcessingResult()

    /** Existing request was updated with newer data */
    data class RequestUpdated(val request: ChatRequest) : IncomingRequestProcessingResult()

    /** Auto-accepted because we already sent a request to this peer */
    data class AutoAccepted(val contact: Contact) : IncomingRequestProcessingResult()
}

/**
 * Handles the coordination logic for processing incoming chat requests.
 *
 * Resolution rules:
 * 1. Already-seen request id -> ignore (already processed)
 * 2. Existing pending outgoing request -> auto-accept (mutual)
 * 3. Existing pending incoming request -> update if newer timestamp
 * 4. Established contact re-invites (new request id) -> re-establish / auto-accept (reconnect)
 * 5. No contact -> create new contact with pending request
 */
interface IncomingChatRequestProcessor {
    suspend fun processIncomingRequest(data: IncomingChatRequestData): Result<IncomingRequestProcessingResult>

    suspend fun processIncomingRequestForOutgoingRequest(
        data: IncomingChatRequestData,
        contact: Contact
    ): Result<IncomingRequestProcessingResult>

    suspend fun acceptIncomingRequest(contact: Contact): Result<Unit>

    suspend fun declineIncomingRequest(contact: Contact): Result<Unit>

    suspend fun markOutgoingRequestAccepted(contact: Contact, ourRequest: ChatRequest, isFromSync: Boolean): Result<Unit>
}

@Singleton
class RealIncomingChatRequestProcessor @Inject constructor(
    private val contactsRepository: ContactsRepository,
    private val chatRequestRepository: ChatRequestRepository,
    private val chatRoomRepository: ChatRoomRepository,
    private val getChatPeerContactDataUseCase: GetChatPeerContactDataUseCase,
    private val verifier: IncomingChatRequestVerifier,
    private val accountRepository: AccountRepository,
    private val ourDeviceKeypairProvider: OurDeviceKeypairProvider,
    private val chatEngine: dagger.Lazy<ChatEngine>,
    private val currentTimeContext: CurrentTimeContext,
    private val chatAcceptanceRepository: ChatAcceptanceRepository,
    private val deleteRoomUseCase: DeleteRoomUseCase,
    private val contactDevicesRepository: ContactDevicesRepository,
) : IncomingChatRequestProcessor {
    override suspend fun processIncomingRequest(
        data: IncomingChatRequestData
    ): Result<IncomingRequestProcessingResult> = runCatching {
        verifier.verify(data.request).getOrThrow()
        if (isCancelled(data.chatRequestId)) return@runCatching IncomingRequestProcessingResult.Ignored.RequestAlreadyCancelled

        val senderAccountId = data.request.peerIdentityAccountId()
        val existingContact = contactsRepository.getContact(senderAccountId)

        Timber.d("Processing incoming request ${data.chatRequestId}, existingContact=${existingContact?.username}, pendingRequestId=${existingContact?.pendingChatRequestId}, hasPushToken=${existingContact?.pushToken != null}")

        when {
            // This chat request has already been processed previously, ignore the request
            chatRequestRepository.getById(data.chatRequestId) != null -> {
                IncomingRequestProcessingResult.Ignored.ChatRequestAlreadyProcessed
            }

            // Existing contact with a pending request
            existingContact != null && existingContact.pendingChatRequestId != null -> {
                handleExistingContactWithRequest(existingContact, data)
            }

            // Established contact re-invites (new request id) -> reconnect, don't ignore.
            existingContact != null -> {
                reestablishContact(existingContact, data)
            }

            // No existing contact - create new
            else -> createNewIncomingRequestChat(data)
        }
    }
        .onSuccess { Timber.d("Processing outcome for request ${data.chatRequestId}: $it") }
        .logFailure("Failed to process incoming chat request")

    override suspend fun processIncomingRequestForOutgoingRequest(
        data: IncomingChatRequestData,
        contact: Contact
    ): Result<IncomingRequestProcessingResult> {
        return runCancellableCatching {
            if (isCancelled(data.chatRequestId)) return@runCancellableCatching IncomingRequestProcessingResult.Ignored.RequestAlreadyCancelled

            if (chatRequestRepository.getById(data.chatRequestId) != null) {
                IncomingRequestProcessingResult.Ignored.ChatRequestAlreadyProcessed
            } else {
                val existingRequest = chatRequestRepository.getByIdOrThrow(contact.pendingChatRequestId!!)
                autoAcceptMutualRequest(contact, existingRequest, data)
            }
        }
    }

    private suspend fun isCancelled(requestId: ChatRequestId): Boolean {
        return chatRequestRepository.getById(requestId)?.status == ChatRequest.Status.CANCELLED
    }

    private suspend fun handleExistingContactWithRequest(
        contact: Contact,
        data: IncomingChatRequestData
    ): IncomingRequestProcessingResult {
        val existingRequest = chatRequestRepository.getById(contact.pendingChatRequestId!!)
            ?: return run {
                Timber.w("Inconsistent db state: contact ${contact.accountId} has chatRequestId but there is no matching ChatRequest found. Fall-backing to create new request")
                createNewIncomingRequestChat(data, contact.username, contact.chatKey)
            }

        return when (existingRequest.direction) {
            // We sent an outgoing request - auto-accept (both parties want to chat)
            ChatRequest.Direction.OUTGOING -> {
                autoAcceptMutualRequest(contact, existingRequest, data)
            }

            // We already have an incoming request from this peer
            ChatRequest.Direction.INCOMING -> {
                updateIfNewer(contact, existingRequest, data)
            }
        }
    }

    private suspend fun reestablishContact(
        contact: Contact,
        data: IncomingChatRequestData
    ): IncomingRequestProcessingResult {
        if (contact.isBlocked) return IncomingRequestProcessingResult.Ignored.SenderBlocked

        // Known contact re-invited (left + came back): recreate the request + auto-accept so both reconnect.
        val created = createNewIncomingRequestChat(data, contact.username, contact.chatKey)
        require(created is IncomingRequestProcessingResult.NewContactCreated)

        acceptIncomingRequestInternal(created.contact)

        return IncomingRequestProcessingResult.AutoAccepted(created.contact)
    }

    private suspend fun autoAcceptMutualRequest(
        contact: Contact,
        ourRequest: ChatRequest,
        incomingData: IncomingChatRequestData
    ): IncomingRequestProcessingResult {
        if (contact.isBlocked) return IncomingRequestProcessingResult.Ignored.SenderBlocked

        val updatedContact = contactsRepository.withTransaction {
            markChatAccepted(contact.accountId)
            chatRequestRepository.updateStatus(ourRequest.id, ChatRequest.Status.ACCEPTED)
            chatRequestRepository.save(createNewChatRequest(incomingData, ChatRequest.Status.ACCEPTED))
            saveWelcomeMessage(contact.accountId, incomingData)
            val updated = updateContactFromRequest(contact, incomingData)
            markOurWelcomeMessageAsRead(ourRequest.welcomeMessageId)
            recordAcceptance(contact.accountId, incomingData.chatRequestId)
            updated
        }

        return IncomingRequestProcessingResult.AutoAccepted(updatedContact)
    }

    override suspend fun acceptIncomingRequest(
        contact: Contact,
    ): Result<Unit> = runCatching {
        acceptIncomingRequestInternal(contact)
    }

    private suspend fun acceptIncomingRequestInternal(contact: Contact) {
        val chatRequestId = contact.pendingChatRequestIdOrThrow()

        contactsRepository.withTransaction {
            markChatAccepted(contact.accountId)
            chatRequestRepository.updateStatus(chatRequestId, ChatRequest.Status.ACCEPTED)
            recordAcceptance(contact.accountId, chatRequestId)
        }
    }

    override suspend fun declineIncomingRequest(contact: Contact): Result<Unit> {
        return runCancellableCatching {
            val chatRequestId = contact.pendingChatRequestIdOrThrow()

            contactsRepository.withTransaction {
                chatRequestRepository.updateStatus(chatRequestId, ChatRequest.Status.DECLINED)
                contactsRepository.deleteContact(contact.accountId)
                deleteRoomUseCase.invoke(ChatId.fromContact(contact.accountId))
            }
        }
    }

    override suspend fun markOutgoingRequestAccepted(
        contact: Contact,
        ourRequest: ChatRequest,
        isFromSync: Boolean,
    ): Result<Unit> = runCatching {
        // One transaction, so the session manager never sees "pending request with non-PENDING status" and tears
        // the session down mid-handshake ("Wait for peer to accept" would stick forever).
        contactsRepository.withTransaction {
            if (isFromSync) {
                contactsRepository.markChatRequestAccepted(contact.accountId, currentTimeContext.currentTime())
                chatRequestRepository.updateStatusFromSync(ourRequest.id, ChatRequest.Status.ACCEPTED)
            } else {
                markChatAccepted(contact.accountId)
                chatRequestRepository.updateStatus(ourRequest.id, ChatRequest.Status.ACCEPTED)
            }
        }
    }.also {
        // Welcome row lives on the receiver, not here — swallow the miss.
        runCatching { markOurWelcomeMessageAsRead(ourRequest.id) }
            .onFailure { Timber.w(it, "markOurWelcomeMessageAsRead failed (non-critical)") }
    }

    private suspend fun markChatAccepted(contactAccountId: AccountId) {
        contactsRepository.markChatRequestAccepted(contactAccountId, currentTimeContext.currentTime())
        contactDevicesRepository.markDevicesLocallyUpdated(contactAccountId)
    }

    private suspend fun updateIfNewer(
        contact: Contact,
        existingRequest: ChatRequest,
        incomingData: IncomingChatRequestData
    ): IncomingRequestProcessingResult {
        val newRequest = createNewChatRequest(incomingData, ChatRequest.Status.PENDING)

        // The request that loses is kept as cancelled, so a later copy of it from the statement store is ignored
        // rather than taken for a new invite once the contact is established.
        return if (newRequest.timestamp > existingRequest.timestamp) {
            chatRequestRepository.updateStatus(existingRequest.id, ChatRequest.Status.CANCELLED)
            chatRequestRepository.save(newRequest)

            // Update contact link
            contactsRepository.updateChatRequestId(contact.accountId, newRequest.id)

            // Update contact with new push token if provided
            updateContactFromRequest(contact, incomingData)

            // Save welcome message if provided
            saveWelcomeMessage(senderAccountId = contact.accountId, incomingData)

            IncomingRequestProcessingResult.RequestUpdated(newRequest)
        } else {
            chatRequestRepository.save(newRequest.copy(status = ChatRequest.Status.CANCELLED))
            IncomingRequestProcessingResult.Ignored.ChatRequestAlreadyProcessed
        }
    }

    private fun createNewChatRequest(incomingData: IncomingChatRequestData, status: ChatRequest.Status): ChatRequest {
        return ChatRequest(
            welcomeMessageId = incomingData.chatRequestId,
            peer = incomingData.request.peerIdentityAccountId(),
            timestamp = incomingData.request.timestamp,
            direction = ChatRequest.Direction.INCOMING,
            status = status,
            delivery = ChatRequest.Delivery.DeliveredUntracked,
            encodedContent = incomingData.request.content.encode(),
        )
    }

    private fun VersionedRequestContent.RequestVersion.encode(): DataByteArray {
        return BinaryScale.encodeToByteArray(this as VersionedRequestContent).toDataByteArray()
    }

    private val IncomingChatRequestData.chatRequestId: ChatRequestId
        get() = request.requestId

    private suspend fun createNewIncomingRequestChat(
        data: IncomingChatRequestData
    ): IncomingRequestProcessingResult {
        val peerAccountId = data.request.peerIdentityAccountId()
        val peer = getChatPeerContactDataUseCase.requirePeer(peerAccountId).getOrThrow()

        return createNewIncomingRequestChat(data, peer.username.getDisplayUsername(), peer.chatKey)
    }

    private suspend fun createNewIncomingRequestChat(
        data: IncomingChatRequestData,
        peerUsername: String?,
        peerChatKey: X25519PublicKey,
    ): IncomingRequestProcessingResult {
        val peerAccountId = data.request.peerIdentityAccountId()

        val request = createNewChatRequest(data, ChatRequest.Status.PENDING)
        chatRequestRepository.save(request)

        val content = extractContent(data.request.content)

        // TODO: We have to set Contact.pendingDevicesFanOut as false here and set it as true after accepting chat request to run fan out
        val contact = Contact(
            accountId = peerAccountId,
            username = peerUsername,
            chatKey = peerChatKey,
            ourMetaAccountId = data.ourMetaAccountId,
            avatarUrl = null,
            sharedSecretDerivationDomain = data.derivationDomain,
            pendingChatRequestId = request.id,
            pushToken = content.pushToken?.token?.toDataByteArray(),
            operatingSystem = content.pushToken?.platform.toOperatingSystem(),
            addedAt = currentTimeContext.currentTime(),
        )
        Timber.d("createNewIncomingRequestChat: contact=$peerUsername, hasPushToken=${contact.pushToken != null}, os=${contact.operatingSystem}")
        contactsRepository.saveContact(contact)
        chatRoomRepository.createRoomIfNotExists(ChatId.fromContact(peerAccountId))

        savePeerDevice(
            contactAccountId = peerAccountId,
            peerStatementAccountId = data.request.proof.signerAccountId(),
            peerDeviceEncPubKey = content.peerDeviceEncPubKey,
            statusSentAt = data.request.timestamp,
        )

        // Save welcome message if provided
        saveWelcomeMessage(peerAccountId, data)

        return IncomingRequestProcessingResult.NewContactCreated(contact, request)
    }

    private suspend fun updateContactFromRequest(
        contact: Contact,
        data: IncomingChatRequestData
    ): Contact {
        val content = extractContent(data.request.content)

        savePeerDevice(
            contactAccountId = contact.accountId,
            peerStatementAccountId = data.request.proof.signerAccountId(),
            peerDeviceEncPubKey = content.peerDeviceEncPubKey,
            statusSentAt = data.request.timestamp,
        )

        if (content.pushToken != null) {
            val pushToken = content.pushToken.token.toDataByteArray()
            val operatingSystem = content.pushToken.platform.toOperatingSystem()
            contactsRepository.updateContactPushToken(contact.accountId, pushToken, operatingSystem)
            return contact.copy(pushToken = pushToken, operatingSystem = operatingSystem)
        }

        return contact
    }

    private suspend fun saveWelcomeMessage(
        senderAccountId: AccountId,
        data: IncomingChatRequestData
    ) {
        val content = extractContent(data.request.content)
        val welcomeMessage = content.welcomeMessage?.toWelcomeContent() ?: return

        val chatMessage = ChatMessage(
            id = data.request.requestId,
            chatId = ChatId.fromContact(senderAccountId),
            timestamp = data.request.timestamp,
            content = ChatMessage.Content.ChatRequest(welcomeMessage),
            origin = ChatMessageOrigin.Contact(senderAccountId),
            status = ChatMessage.Status.NEW,
            sortOrder = null,
        )
        chatEngine.get().saveMessage(chatMessage)
    }

    private suspend fun markOurWelcomeMessageAsRead(welcomeMessageId: ChatMessageId) {
        chatEngine.get().markMessageAsRead(welcomeMessageId)
    }

    // The acceptance is delivered from a per-request account by ChatAcceptanceDeliveryService, not by the chat session.
    private suspend fun recordAcceptance(peerAccountId: AccountId, requestId: ChatRequestId) {
        val messageId = saveChatAcceptedMessage(peerAccountId, requestId)
        val acceptance = ChatAcceptance(
            contactAccountId = peerAccountId,
            requestId = requestId,
            messageId = messageId,
            acceptedAt = currentTimeContext.currentTime(),
            delivery = ChatRequest.Delivery.Undelivered,
        )
        chatAcceptanceRepository.save(acceptance)
    }

    private suspend fun saveChatAcceptedMessage(
        peerAccountId: AccountId,
        requestId: String
    ): ChatMessageId {
        val ourPAppDevice = buildPAppDevice()

        // We use a fresh message id here: this will duplicate "Chat accepted" upon reinstall and it is expected for now
        // NB: Using deterministic id is not trivial since it would count as "already present" on recipient side
        // and wont trigger save message processors
        val chatMessage = ChatMessage.new(
            chatId = ChatId.fromContact(peerAccountId),
            content = ChatMessage.Content.DeviceChatAccepted(requestId, ourPAppDevice),
            origin = ChatMessageOrigin.User,
            status = ChatMessage.Status.NEW
        )
        chatEngine.get().saveMessage(chatMessage)
        return chatMessage.id
    }

    private suspend fun buildPAppDevice(): DeviceInfo {
        val walletAccount = accountRepository.getWalletAccount()
        return DeviceInfo(
            statementAccountId = walletAccount.defaultAccountId(),
            encryptionPublicKey = ourDeviceKeypairProvider.publicKey(),
        )
    }

    private fun extractContent(content: VersionedRequestContent.RequestVersion): NormalizedRequestContent {
        return when (content) {
            is VersionedRequestContent.V1 -> NormalizedRequestContent(
                pushToken = content.content.pushToken,
                welcomeMessage = content.content.welcomeMessage,
                peerDeviceEncPubKey = null,
            )

            is VersionedRequestContent.V2 -> NormalizedRequestContent(
                pushToken = content.content.pushToken,
                welcomeMessage = content.content.welcomeMessage,
                peerDeviceEncPubKey = content.content.deviceEncPubKey.toDomain().getOrThrow(),
            )
        }
    }

    private suspend fun savePeerDevice(
        contactAccountId: AccountId,
        peerStatementAccountId: AccountId,
        peerDeviceEncPubKey: X25519PublicKey?,
        statusSentAt: Long,
    ) {
        if (peerDeviceEncPubKey == null) return

        contactDevicesRepository.addDevice(ContactDevice(contactAccountId, peerStatementAccountId, peerDeviceEncPubKey), statusSentAt)
    }

    private data class NormalizedRequestContent(
        val pushToken: TokenContent?,
        val welcomeMessage: RichTextContent?,
        val peerDeviceEncPubKey: X25519PublicKey?,
    )

    private fun RichTextContent.toWelcomeContent(): ChatMessage.Content.RichText {
        return ChatMessage.Content.RichText(
            text = text,
            attachments = emptyList()
        )
    }

    private fun TokenPlatform?.toOperatingSystem(): OperatingSystem {
        return when (this) {
            null -> OperatingSystem.UNKNOWN

            TokenPlatform.ANDROID -> OperatingSystem.ANDROID

            TokenPlatform.IOS,
            TokenPlatform.IOS_VOIP -> OperatingSystem.IOS
        }
    }
}
