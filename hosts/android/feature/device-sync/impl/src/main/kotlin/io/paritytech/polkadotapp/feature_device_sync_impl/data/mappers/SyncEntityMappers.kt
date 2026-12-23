package io.paritytech.polkadotapp.feature_device_sync_impl.data.mappers

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.encodeToByteArray
import io.paritytech.polkadotapp.chains.network.binding.Balance
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.scale.toDomain
import io.paritytech.polkadotapp.common.domain.model.scale.toScale
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.utils.decodeFromByteArrayCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplyRemoteChatMessageUseCase.MessageForSync
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ChatStateSyncUseCase.SettledPayment
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRequestId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatStateForSync
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ContactDevice
import io.paritytech.polkadotapp.feature_chats_transport_protocol.scale.ChatMessageStatement
import io.paritytech.polkadotapp.feature_chats_transport_protocol.scale.IncomingStatusScale
import io.paritytech.polkadotapp.feature_chats_transport_protocol.scale.LocalMessageScale
import io.paritytech.polkadotapp.feature_chats_transport_protocol.scale.LocalStatusScale
import io.paritytech.polkadotapp.feature_chats_transport_protocol.scale.OutgoingStatusScale
import io.paritytech.polkadotapp.feature_chats_transport_protocol.scale.VersionedRequestContent
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.CoinageInstallationId
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.CoinageKeyIndex
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.HandedOffCoin
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.ChatBlockStateScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.ChatIdScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.ChatSeenStateScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.CoinageMessageStatusScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.CoinageMessageStatusUpdateScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.ContactDeviceChangeScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.ContactDeviceStatusScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.DeviceStatusScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.HandedOffCoinScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.IncomingChatRequestScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.IncomingRequestStatusScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.IncomingRequestStatusUpdateScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.LocalDeviceScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.OutgoingChatRequestScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.OutgoingRequestStatusScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.OutgoingRequestStatusUpdateScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SeenMarkScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SyncEntityScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SyncMessageScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SyncUpdateAckScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SyncUpdateScale
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncEntity
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncMessage
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncUpdate
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncedDevice
import timber.log.Timber
import kotlin.time.Instant

fun SyncMessage.toScale(): SyncMessageScale = when (this) {
    is SyncMessage.Update -> SyncMessageScale.Update(update.toScale())
    is SyncMessage.Ack -> SyncMessageScale.Ack(SyncUpdateAckScale(updateId))
}

fun SyncMessageScale.toDomain(): SyncMessage = when (this) {
    is SyncMessageScale.Update -> SyncMessage.Update(update.toDomain())
    is SyncMessageScale.Ack -> SyncMessage.Ack(ack.id)
}

fun SyncEntity.toScale(): SyncEntityScale = when (this) {
    is SyncEntity.Devices -> SyncEntityScale.Devices(devices.map { it.toScale() })
    is SyncEntity.ChatsAdded -> SyncEntityScale.ChatsAdded(contacts.map { it.toChatIdScale() })
    is SyncEntity.ChatsRemoved -> SyncEntityScale.ChatsRemoved(contacts.map { it.toChatIdScale() })
    is SyncEntity.Messages -> SyncEntityScale.Messages(messages.mapNotNull { it.toScaleOrNull() })
    is SyncEntity.ChatsBlocked -> SyncEntityScale.ChatsBlocked(states.map { it.toScale() })
    is SyncEntity.IncomingRequestsAdded -> SyncEntityScale.IncomingRequestsAdded(requests.map { it.toScale() })
    is SyncEntity.IncomingRequestsStatusUpdated -> SyncEntityScale.IncomingRequestsStatusUpdated(updates.map { it.toScale() })
    is SyncEntity.OutgoingRequestsAdded -> SyncEntityScale.OutgoingRequestsAdded(requests.mapNotNull { it.toScaleOrNull() })
    is SyncEntity.OutgoingRequestsStatusUpdated -> SyncEntityScale.OutgoingRequestsStatusUpdated(updates.map { it.toScale() })
    is SyncEntity.ContactDevicesChanged -> SyncEntityScale.ContactDevicesChanged(changes.map { it.toScale() })
    is SyncEntity.CoinsHandedOff -> SyncEntityScale.CoinsHandedOff(coins.map { it.toScale() })
    is SyncEntity.CoinageMessagesStatusUpdated -> SyncEntityScale.CoinageMessagesStatusUpdated(payments.map { it.toScale() })
    is SyncEntity.ChatsSeenStateUpdated -> SyncEntityScale.ChatsSeenStateUpdated(states.map { it.toScale() })
    is SyncEntity.NftPurses -> SyncEntityScale.NftPurses(purses.map { it.toScale() })
    is SyncEntity.NftHandoffs -> SyncEntityScale.NftHandoffs(handoffs.map { it.toScale() })
    is SyncEntity.NftCheques -> SyncEntityScale.NftCheques(cheques.map { it.toScale() })
}

private fun SyncUpdate.toScale(): SyncUpdateScale {
    return SyncUpdateScale(id = id, entities = entities.map { it.toScale() }, timePoint = timePoint.toTimePointScale())
}

private fun SyncUpdateScale.toDomain(): SyncUpdate {
    return SyncUpdate(id = id, entities = entities.map { it.toDomain() }, timePoint = timePoint.toTimePointInstant())
}

private fun SyncEntityScale.toDomain(): SyncEntity = when (this) {
    is SyncEntityScale.Devices -> SyncEntity.Devices(devices.mapNotNull { it.toDomainOrNull() })
    is SyncEntityScale.ChatsAdded -> SyncEntity.ChatsAdded(chats.map { it.toAccountId() })
    is SyncEntityScale.ChatsRemoved -> SyncEntity.ChatsRemoved(chats.map { it.toAccountId() })
    is SyncEntityScale.Messages -> SyncEntity.Messages(messages.map { it.toDomain() })
    is SyncEntityScale.ChatsBlocked -> SyncEntity.ChatsBlocked(states.map { it.toDomain() })
    is SyncEntityScale.IncomingRequestsAdded -> SyncEntity.IncomingRequestsAdded(requests.mapNotNull { it.toDomainOrNull() })
    is SyncEntityScale.IncomingRequestsStatusUpdated ->
        SyncEntity.IncomingRequestsStatusUpdated(updates.mapNotNull { it.toDomainOrNull() })

    is SyncEntityScale.OutgoingRequestsAdded -> SyncEntity.OutgoingRequestsAdded(requests.mapNotNull { it.toDomainOrNull() })
    is SyncEntityScale.OutgoingRequestsStatusUpdated ->
        SyncEntity.OutgoingRequestsStatusUpdated(updates.mapNotNull { it.toDomainOrNull() })

    is SyncEntityScale.ContactDevicesChanged -> SyncEntity.ContactDevicesChanged(changes.mapNotNull { it.toDomainOrNull() })
    is SyncEntityScale.ChatsSeenStateUpdated -> SyncEntity.ChatsSeenStateUpdated(states.map { it.toDomain() })
    is SyncEntityScale.NftPurses -> SyncEntity.NftPurses(purses.map { it.toDomain() })
    is SyncEntityScale.NftHandoffs -> SyncEntity.NftHandoffs(handoffs.map { it.toDomain() })
    is SyncEntityScale.NftCheques -> SyncEntity.NftCheques(cheques.mapNotNull { it.toDomainOrNull() })
    is SyncEntityScale.CoinsHandedOff -> SyncEntity.CoinsHandedOff(coins.mapNotNull { it.toDomainOrNull() })
    is SyncEntityScale.CoinageMessagesStatusUpdated -> SyncEntity.CoinageMessagesStatusUpdated(updates.mapNotNull { it.toDomainOrNull() })
}

private fun SyncedDevice.toScale(): LocalDeviceScale {
    return LocalDeviceScale(
        statementAccountId = statementAccountId.value,
        encryptionPublicKey = encryptionPublicKey.toScale(),
        status = DeviceStatusScale.ACTIVE,
        lastUpdate = lastUpdate.toTimePointScale(),
    )
}

private fun LocalDeviceScale.toDomainOrNull(): SyncedDevice? {
    val key = encryptionPublicKey.toDomain()
        .onFailure { Timber.w(it, "SyncEntityMappers: invalid encryption key of a synced device") }
        .getOrNull() ?: return null

    return SyncedDevice(AccountId(statementAccountId), key, lastUpdate.toTimePointInstant())
}

private fun MessageForSync.toScaleOrNull(): LocalMessageScale? {
    return BinaryScale.decodeFromByteArrayCatching<ChatMessageStatement>(encoded)
        .onFailure { Timber.w(it, "SyncEntityMappers: failed to decode outbound chat message for sync") }
        .getOrNull()
        ?.let { remote ->
            LocalMessageScale(remote = remote, peerId = peerAccountId.value, status = toLocalStatusScale(), order = order.toULong())
        }
}

private fun LocalMessageScale.toDomain(): MessageForSync {
    return MessageForSync(
        encoded = BinaryScale.encodeToByteArray<ChatMessageStatement>(remote),
        peerAccountId = AccountId(peerId),
        isOutgoing = status is LocalStatusScale.Outgoing,
        status = status.toDomain(),
        order = order.toLong(),
    )
}

private fun MessageForSync.toLocalStatusScale(): LocalStatusScale {
    return if (isOutgoing) LocalStatusScale.Outgoing(status.toOutgoingScale()) else LocalStatusScale.Incoming(status.toIncomingScale())
}

private fun ChatMessage.Status.toOutgoingScale(): OutgoingStatusScale = when (this) {
    ChatMessage.Status.PROCESSING -> OutgoingStatusScale.NEW
    ChatMessage.Status.NEW,
    ChatMessage.Status.IS_SENT -> OutgoingStatusScale.SENT

    ChatMessage.Status.IS_DELIVERED,
    ChatMessage.Status.IS_READ -> OutgoingStatusScale.DELIVERED

    // Failed-to-deliver messages were never sent; the wire scale has no failed state, so treat as not-yet-delivered.
    ChatMessage.Status.DELIVERY_FAILED -> OutgoingStatusScale.NEW
}

private fun ChatMessage.Status.toIncomingScale(): IncomingStatusScale = when (this) {
    ChatMessage.Status.PROCESSING,
    ChatMessage.Status.NEW,
    ChatMessage.Status.IS_SENT,
    ChatMessage.Status.IS_DELIVERED,
    // DELIVERY_FAILED is only ever set on outgoing messages; map defensively for exhaustiveness.
    ChatMessage.Status.DELIVERY_FAILED -> IncomingStatusScale.NEW

    ChatMessage.Status.IS_READ -> IncomingStatusScale.SEEN
}

private fun LocalStatusScale.toDomain(): ChatMessage.Status = when (this) {
    is LocalStatusScale.Outgoing -> when (status) {
        OutgoingStatusScale.NEW -> ChatMessage.Status.PROCESSING
        OutgoingStatusScale.SENT -> ChatMessage.Status.IS_SENT
        OutgoingStatusScale.DELIVERED -> ChatMessage.Status.IS_DELIVERED
    }

    is LocalStatusScale.Incoming -> when (status) {
        IncomingStatusScale.NEW -> ChatMessage.Status.NEW
        IncomingStatusScale.SEEN -> ChatMessage.Status.IS_READ
    }
}

private fun ChatStateForSync.BlockState.toScale(): ChatBlockStateScale {
    return ChatBlockStateScale(chatId = accountId.toChatIdScale(), blocked = isBlocked)
}

private fun ChatBlockStateScale.toDomain(): ChatStateForSync.BlockState {
    return ChatStateForSync.BlockState(chatId.toAccountId(), isBlocked = blocked)
}

private fun ChatStateForSync.IncomingRequest.toScale(): IncomingChatRequestScale {
    return IncomingChatRequestScale(
        requestId = id,
        peer = peer.value,
        timestamp = timestamp.toULong(),
        status = isAccepted.toIncomingStatusScale(),
        content = encodedContent?.let { decodeRequestContentOrNull(id, it.value) },
        order = order.toULong(),
    )
}

private fun IncomingChatRequestScale.toDomainOrNull(): ChatStateForSync.IncomingRequest? {
    val isAccepted = status.isAcceptedOrNull() ?: return null
    return ChatStateForSync.IncomingRequest(
        id = requestId,
        peer = AccountId(peer),
        timestamp = timestamp.toLong(),
        isAccepted = isAccepted,
        encodedContent = content?.let { BinaryScale.encodeToByteArray(it).toDataByteArray() },
        order = order.toLong(),
    )
}

private fun ChatStateForSync.IncomingRequestUpdate.toScale(): IncomingRequestStatusUpdateScale {
    return IncomingRequestStatusUpdateScale(requestId = id, status = isAccepted.toIncomingStatusScale())
}

private fun IncomingRequestStatusUpdateScale.toDomainOrNull(): ChatStateForSync.IncomingRequestUpdate? {
    val isAccepted = status.isAcceptedOrNull() ?: return null
    return ChatStateForSync.IncomingRequestUpdate(requestId, isAccepted)
}

private fun Boolean.toIncomingStatusScale(): IncomingRequestStatusScale {
    return if (this) IncomingRequestStatusScale.ACCEPTED else IncomingRequestStatusScale.DECLINED
}

private fun IncomingRequestStatusScale.isAcceptedOrNull(): Boolean? = when (this) {
    IncomingRequestStatusScale.PENDING -> null
    IncomingRequestStatusScale.ACCEPTED -> true
    IncomingRequestStatusScale.DECLINED -> false
}

private fun ChatStateForSync.OutgoingRequest.toScaleOrNull(): OutgoingChatRequestScale? {
    return decodeRequestContentOrNull(id, encodedContent)?.let { content ->
        OutgoingChatRequestScale(
            requestId = id,
            peer = peer.value,
            timestamp = timestamp.toULong(),
            status = if (isAccepted) OutgoingRequestStatusScale.ACCEPTED else OutgoingRequestStatusScale.PENDING,
            content = content,
            order = order.toULong(),
        )
    }
}

private fun OutgoingChatRequestScale.toDomainOrNull(): ChatStateForSync.OutgoingRequest? {
    val isAccepted = when (status) {
        OutgoingRequestStatusScale.PENDING -> false
        OutgoingRequestStatusScale.ACCEPTED -> true
        OutgoingRequestStatusScale.CANCELLED -> return null
    }

    return ChatStateForSync.OutgoingRequest(
        id = requestId,
        peer = AccountId(peer),
        timestamp = timestamp.toLong(),
        isAccepted = isAccepted,
        encodedContent = BinaryScale.encodeToByteArray(content),
        order = order.toLong(),
    )
}

private fun decodeRequestContentOrNull(requestId: ChatRequestId, encodedContent: ByteArray): VersionedRequestContent? {
    return BinaryScale.decodeFromByteArrayCatching<VersionedRequestContent>(encodedContent)
        .onFailure { Timber.w(it, "SyncEntityMappers: failed to decode content of request $requestId") }
        .getOrNull()
}

private fun ChatStateForSync.OutgoingRequestUpdate.toScale(): OutgoingRequestStatusUpdateScale {
    return OutgoingRequestStatusUpdateScale(
        requestId = id,
        status = if (isCancelled) OutgoingRequestStatusScale.CANCELLED else OutgoingRequestStatusScale.ACCEPTED,
    )
}

private fun OutgoingRequestStatusUpdateScale.toDomainOrNull(): ChatStateForSync.OutgoingRequestUpdate? = when (status) {
    OutgoingRequestStatusScale.PENDING -> null
    OutgoingRequestStatusScale.ACCEPTED -> ChatStateForSync.OutgoingRequestUpdate(requestId, isCancelled = false)
    OutgoingRequestStatusScale.CANCELLED -> ChatStateForSync.OutgoingRequestUpdate(requestId, isCancelled = true)
}

private fun ChatStateForSync.ContactDeviceChange.toScale(): ContactDeviceChangeScale {
    return ContactDeviceChangeScale(
        chatId = device.contactAccountId.toChatIdScale(),
        statementAccountId = device.statementAccountId.value,
        encryptionPublicKey = device.encryptionPublicKey.toScale(),
        status = if (isActive) ContactDeviceStatusScale.ACTIVE else ContactDeviceStatusScale.INACTIVE,
        statusSentAt = statusSentAt.toULong(),
    )
}

private fun ContactDeviceChangeScale.toDomainOrNull(): ChatStateForSync.ContactDeviceChange? {
    val contactAccountId = chatId.toAccountId()
    val encryptionPublicKey = encryptionPublicKey.toDomain()
        .onFailure { Timber.w(it, "SyncEntityMappers: invalid encryption key of a device of contact $contactAccountId") }
        .getOrNull() ?: return null

    return ChatStateForSync.ContactDeviceChange(
        device = ContactDevice(contactAccountId, AccountId(statementAccountId), encryptionPublicKey),
        isActive = status == ContactDeviceStatusScale.ACTIVE,
        statusSentAt = statusSentAt.toLong(),
    )
}

private fun HandedOffCoin.toScale(): HandedOffCoinScale {
    return HandedOffCoinScale(
        installationId = index.installation.value.value,
        derivationIndex = index.item.toULong(),
        exponent = exponent.toShort(),
    )
}

private fun HandedOffCoinScale.toDomainOrNull(): HandedOffCoin? {
    if (derivationIndex > Int.MAX_VALUE.toULong()) {
        Timber.w("SyncEntityMappers: derivation index $derivationIndex of a handed-off coin does not fit, skipping")
        return null
    }

    return HandedOffCoin(
        index = CoinageKeyIndex(CoinageInstallationId(installationId.toDataByteArray()), derivationIndex.toInt()),
        exponent = exponent.toInt(),
    )
}

private fun ChatStateForSync.SeenState.toScale(): ChatSeenStateScale {
    return ChatSeenStateScale(
        chatId = contactAccountId.toChatIdScale(),
        peerSeen = peerSeen?.toScale(),
        sentSeen = sentSeen?.toScale(),
    )
}

private fun ChatStateForSync.SeenMark.toScale() = SeenMarkScale(messageId = messageId, timestamp = timestamp.toULong())

private fun ChatSeenStateScale.toDomain(): ChatStateForSync.SeenState {
    return ChatStateForSync.SeenState(
        contactAccountId = chatId.toAccountId(),
        peerSeen = peerSeen?.toDomain(),
        sentSeen = sentSeen?.toDomain(),
    )
}

private fun SeenMarkScale.toDomain() = ChatStateForSync.SeenMark(messageId = messageId, timestamp = timestamp.toLong())

private fun SettledPayment.toScale(): CoinageMessageStatusUpdateScale {
    return CoinageMessageStatusUpdateScale(
        chatId = contactAccountId.toChatIdScale(),
        messageId = messageId,
        status = when (val result = outcome) {
            is SettledPayment.Outcome.Claimed -> CoinageMessageStatusScale.Claimed(result.partial?.value)
            SettledPayment.Outcome.Failed -> CoinageMessageStatusScale.Failed
            is SettledPayment.Outcome.Reclaimed -> CoinageMessageStatusScale.Reclaimed(result.amount.value)
        },
    )
}

private fun CoinageMessageStatusUpdateScale.toDomainOrNull(): SettledPayment? {
    val outcome = when (val status = status) {
        CoinageMessageStatusScale.None -> return null
        is CoinageMessageStatusScale.Claimed -> SettledPayment.Outcome.Claimed(status.partial?.let(::Balance))
        CoinageMessageStatusScale.Failed -> SettledPayment.Outcome.Failed
        is CoinageMessageStatusScale.Reclaimed -> SettledPayment.Outcome.Reclaimed(Balance(status.amount))
    }

    return SettledPayment(contactAccountId = chatId.toAccountId(), messageId = messageId, outcome = outcome)
}

private fun AccountId.toChatIdScale(): ChatIdScale = ChatIdScale.Contact(value)

private fun ChatIdScale.toAccountId(): AccountId = when (this) {
    is ChatIdScale.Contact -> AccountId(accountId)
}

internal fun Instant.toTimePointScale(): ULong = toEpochMilliseconds().toULong()

internal fun ULong.toTimePointInstant(): Instant = Instant.fromEpochMilliseconds(toLong())
