package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.AddContactUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplyRemoteChatMessageUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplyRemoteChatMessageUseCase.Placement
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplySyncedChatStateUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.RemoveContactUseCase
import kotlinx.coroutines.CancellationException
import timber.log.Timber
import javax.inject.Inject

/**
 * Applies a peer's inbound [SyncUpdate] to local state. Inbound `Devices` are ignored —
 * our own SSO sessions list is authoritative.
 */
class SyncEntityApplier @Inject constructor(
    private val addContactUseCase: AddContactUseCase,
    private val removeContactUseCase: RemoveContactUseCase,
    private val applyRemoteChatMessageUseCase: ApplyRemoteChatMessageUseCase,
    private val applySyncedChatStateUseCase: ApplySyncedChatStateUseCase,
) {
    suspend fun apply(update: SyncUpdate, messagePlacement: Placement) {
        for (entity in update.entities) {
            runCatching {
                when (entity) {
                    is SyncEntity.Devices -> Unit
                    is SyncEntity.ChatsAdded -> applyChatsAdded(entity)
                    is SyncEntity.ChatsRemoved -> applyChatsRemoved(entity, removedAt = update.timePoint.toEpochMilliseconds())
                    is SyncEntity.Messages -> applyMessages(entity, messagePlacement)
                    is SyncEntity.ChatsBlocked -> applySyncedChatStateUseCase.applyBlockStates(entity.states)
                    is SyncEntity.IncomingRequestsAdded -> applySyncedChatStateUseCase.applyIncomingRequests(entity.requests)
                    is SyncEntity.IncomingRequestsStatusUpdated -> applySyncedChatStateUseCase.applyIncomingRequestUpdates(entity.updates)
                    is SyncEntity.OutgoingRequestsAdded -> applyOutgoingRequestsAdded(entity)
                    is SyncEntity.OutgoingRequestsStatusUpdated -> applySyncedChatStateUseCase.applyOutgoingRequestUpdates(
                        updates = entity.updates,
                        removedAt = update.timePoint.toEpochMilliseconds(),
                    )
                    is SyncEntity.ContactDevicesChanged -> applySyncedChatStateUseCase.applyContactDevices(entity.changes)
                }
            }.onFailure { error ->
                if (error is CancellationException) throw error
                Timber.w(error, "SyncEntityApplier: failed to apply entity ${entity::class.simpleName} from update id=${update.id} — skipping")
            }
        }
    }

    private suspend fun applyChatsAdded(entity: SyncEntity.ChatsAdded) {
        addContactUseCase.addAlreadyEstablishedContactsById(entity.contacts)
            .onFailure { Timber.w(it, "SyncEntityApplier: failed to bootstrap ${entity.contacts.size} contacts") }
    }

    private suspend fun applyChatsRemoved(entity: SyncEntity.ChatsRemoved, removedAt: Long) {
        entity.contacts.forEach { accountId ->
            removeContactUseCase.recordRemoteContactRemoval(accountId = accountId, removedAt = removedAt)
        }
    }

    private suspend fun applyOutgoingRequestsAdded(entity: SyncEntity.OutgoingRequestsAdded) {
        applySyncedChatStateUseCase.applyPendingOutgoingRequests(entity.requests)
            .onFailure { Timber.w(it, "SyncEntityApplier: failed to add contacts for ${entity.requests.size} outgoing requests") }
    }

    private suspend fun applyMessages(entity: SyncEntity.Messages, placement: Placement) {
        entity.messages.forEach { message ->
            runCatching {
                applyRemoteChatMessageUseCase.apply(
                    encoded = message.encoded,
                    peerAccountId = message.peerAccountId,
                    isOutgoing = message.isOutgoing,
                    status = message.status,
                    placement = placement,
                )
            }.onFailure { error ->
                if (error is CancellationException) throw error
                Timber.w(error, "SyncEntityApplier: failed to apply a message from ${message.peerAccountId} — skipping")
            }
        }
    }
}
