package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.X25519PublicKey
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplyRemoteChatMessageUseCase.MessageForSync
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ChatStateSyncUseCase.SettledPayment
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatStateForSync
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.HandedOffCoin
import uniffi.truapi.TransferredCheque
import uniffi.truapi.TransferredHandoff
import uniffi.truapi.TransferredPurse
import kotlin.time.Instant

typealias SyncUpdateId = UInt

sealed interface SyncEntity {
    class Devices(val devices: List<SyncedDevice>) : SyncEntity

    class ChatsAdded(val contacts: List<AccountId>) : SyncEntity

    class ChatsRemoved(val contacts: List<AccountId>) : SyncEntity

    class Messages(val messages: List<MessageForSync>) : SyncEntity

    class ChatsBlocked(val states: List<ChatStateForSync.BlockState>) : SyncEntity

    class IncomingRequestsAdded(val requests: List<ChatStateForSync.IncomingRequest>) : SyncEntity

    class IncomingRequestsStatusUpdated(val updates: List<ChatStateForSync.IncomingRequestUpdate>) : SyncEntity

    class OutgoingRequestsAdded(val requests: List<ChatStateForSync.OutgoingRequest>) : SyncEntity

    class OutgoingRequestsStatusUpdated(val updates: List<ChatStateForSync.OutgoingRequestUpdate>) : SyncEntity

    class ContactDevicesChanged(val changes: List<ChatStateForSync.ContactDeviceChange>) : SyncEntity

    class CoinsHandedOff(val coins: List<HandedOffCoin>) : SyncEntity

    class CoinageMessagesStatusUpdated(val payments: List<SettledPayment>) : SyncEntity

    class ChatsSeenStateUpdated(val states: List<ChatStateForSync.SeenState>) : SyncEntity

    /** NFT data of the core. Only a device transfer carries it. */
    sealed interface Nft : SyncEntity

    class NftPurses(val purses: List<TransferredPurse>) : Nft

    class NftHandoffs(val handoffs: List<TransferredHandoff>) : Nft

    class NftCheques(val cheques: List<TransferredCheque>) : Nft
}

class SyncedDevice(
    val statementAccountId: AccountId,
    val encryptionPublicKey: X25519PublicKey,
    val lastUpdate: Instant,
)

class SyncUpdate(
    val id: SyncUpdateId,
    val entities: List<SyncEntity>,
    val timePoint: Instant,
)

sealed interface SyncMessage {
    class Update(val update: SyncUpdate) : SyncMessage

    class Ack(val updateId: SyncUpdateId) : SyncMessage
}

fun List<SyncEntity>.itemCount(): Int = sumOf { entity ->
    when (entity) {
        is SyncEntity.Devices -> entity.devices.size
        is SyncEntity.ChatsAdded -> entity.contacts.size
        is SyncEntity.ChatsRemoved -> entity.contacts.size
        is SyncEntity.Messages -> entity.messages.size
        is SyncEntity.ChatsBlocked -> entity.states.size
        is SyncEntity.IncomingRequestsAdded -> entity.requests.size
        is SyncEntity.IncomingRequestsStatusUpdated -> entity.updates.size
        is SyncEntity.OutgoingRequestsAdded -> entity.requests.size
        is SyncEntity.OutgoingRequestsStatusUpdated -> entity.updates.size
        is SyncEntity.ContactDevicesChanged -> entity.changes.size
        is SyncEntity.CoinsHandedOff -> entity.coins.size
        is SyncEntity.CoinageMessagesStatusUpdated -> entity.payments.size
        is SyncEntity.ChatsSeenStateUpdated -> entity.states.size
        is SyncEntity.NftPurses -> entity.purses.size
        is SyncEntity.NftHandoffs -> entity.handoffs.size
        is SyncEntity.NftCheques -> entity.cheques.size
    }
}
