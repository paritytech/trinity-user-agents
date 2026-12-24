package io.paritytech.polkadotapp.feature_chats_api.domain.model

import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.DataByteArray

class ChatStateForSync(
    val blockStates: List<BlockState>,
    val processedIncomingRequests: List<IncomingRequest>,
    val outgoingRequests: List<OutgoingRequest>,
    val outgoingRequestUpdates: List<OutgoingRequestUpdate>,
    val contactDevices: List<ContactDeviceChange>,
) {
    class BlockState(val accountId: AccountId, val isBlocked: Boolean)

    class IncomingRequest(
        val id: ChatRequestId,
        val peer: AccountId,
        val timestamp: Long,
        val isAccepted: Boolean,
        val encodedContent: DataByteArray?,
        val order: Long,
    )

    class IncomingRequestUpdate(val id: ChatRequestId, val isAccepted: Boolean)

    class OutgoingRequest(
        val id: ChatRequestId,
        val peer: AccountId,
        val timestamp: Long,
        val isAccepted: Boolean,
        val encodedContent: ByteArray,
        val order: Long,
    )

    class OutgoingRequestUpdate(val id: ChatRequestId, val isCancelled: Boolean)

    class ContactDeviceChange(val device: ContactDevice, val isActive: Boolean, val statusSentAt: Long)

    class SeenState(val contactAccountId: AccountId, val peerSeen: SeenMark?, val sentSeen: SeenMark?)

    class SeenMark(val messageId: ChatMessageId, val timestamp: Long)
}
