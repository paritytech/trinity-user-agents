package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.AddContactUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplyRemoteChatMessageUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplySyncedChatStateUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ChatStateSyncUseCase.SettledPayment
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.RemoveContactUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.model.SyncedMessagePlacement
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.CoinageStateSyncUseCase
import io.paritytech.polkadotapp.feature_products_api.domain.deviceTransfer.CoreDeviceTransferUseCase
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import timber.log.Timber
import uniffi.truapi.CoreDeviceTransferBatch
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
    private val coinageStateSyncUseCase: CoinageStateSyncUseCase,
    private val coreDeviceTransferUseCase: CoreDeviceTransferUseCase,
) {
    suspend fun apply(update: SyncUpdate, messagePlacement: SyncedMessagePlacement): List<SettledPayment> {
        val waitingPayments = mutableListOf<SettledPayment>()

        for (entity in update.entities) {
            val applied = when (entity) {
                is SyncEntity.Messages -> applyMessagesSkippingFailures(entity, messagePlacement)
                else -> applyEntity(entity, update, messagePlacement)
            }

            applied
                .onSuccess { waitingPayments += it }
                .onFailure { error ->
                    Timber.w(error, "SyncEntityApplier: failed to apply entity ${entity::class.simpleName} from update id=${update.id} — skipping")
                }
        }

        return waitingPayments
    }

    suspend fun applyUntilFirstFailure(update: SyncUpdate, messagePlacement: SyncedMessagePlacement): Result<List<SettledPayment>> {
        return update.entities.fold(Result.success(emptyList<SettledPayment>())) { applied, entity ->
            applied.flatMap { waitingPayments ->
                applyEntity(entity, update, messagePlacement)
                    .map { waitingPayments + it }
                    .onFailure { error ->
                        Timber.w(error, "SyncEntityApplier: failed to apply entity ${entity::class.simpleName} from update id=${update.id}")
                    }
            }
        }
    }

    suspend fun applySettledPayments(payments: List<SettledPayment>): List<SettledPayment> {
        return applySyncedChatStateUseCase.applySettledPayments(payments)
    }

    private suspend fun applyEntity(
        entity: SyncEntity,
        update: SyncUpdate,
        messagePlacement: SyncedMessagePlacement,
    ): Result<List<SettledPayment>> = when (entity) {
        is SyncEntity.Devices -> Result.success(emptyList())
        is SyncEntity.CoinsHandedOff -> applyWithoutWaitingPayments { coinageStateSyncUseCase.applyHandedOffCoins(entity.coins) }
        is SyncEntity.CoinageMessagesStatusUpdated -> runCancellableCatching { applySettledPayments(entity.payments) }
        is SyncEntity.ChatsAdded -> applyCatching { addContactUseCase.addAlreadyEstablishedContactsById(entity.contacts) }
        is SyncEntity.ChatsRemoved -> applyWithoutWaitingPayments {
            applyChatsRemoved(entity, removedAt = update.timePoint.toEpochMilliseconds())
        }
        is SyncEntity.Messages -> applyWithoutWaitingPayments {
            entity.messages.forEach { message -> applyRemoteChatMessageUseCase.apply(message, messagePlacement) }
        }
        is SyncEntity.ChatsBlocked -> applyWithoutWaitingPayments { applySyncedChatStateUseCase.applyBlockStates(entity.states) }
        is SyncEntity.IncomingRequestsAdded -> applyWithoutWaitingPayments {
            applySyncedChatStateUseCase.applyIncomingRequests(entity.requests, messagePlacement)
        }
        is SyncEntity.IncomingRequestsStatusUpdated -> applyWithoutWaitingPayments {
            applySyncedChatStateUseCase.applyIncomingRequestUpdates(entity.updates)
        }
        is SyncEntity.OutgoingRequestsAdded -> applyCatching {
            applySyncedChatStateUseCase.applyOutgoingRequests(entity.requests, messagePlacement)
        }
        is SyncEntity.OutgoingRequestsStatusUpdated -> applyWithoutWaitingPayments {
            applySyncedChatStateUseCase.applyOutgoingRequestUpdates(
                updates = entity.updates,
                removedAt = update.timePoint.toEpochMilliseconds(),
            )
        }
        is SyncEntity.ContactDevicesChanged -> applyWithoutWaitingPayments { applySyncedChatStateUseCase.applyContactDevices(entity.changes) }
        is SyncEntity.ChatsSeenStateUpdated -> applyWithoutWaitingPayments { applySyncedChatStateUseCase.applySeenStates(entity.states) }
        is SyncEntity.Nft -> applyNftSkippingFailure(entity)
    }

    // The core finds the NFTs themselves again, so a failure here must not stop the chats and coins.
    private suspend fun applyNftSkippingFailure(entity: SyncEntity.Nft): Result<List<SettledPayment>> {
        coreDeviceTransferUseCase.apply(CoreDeviceTransferBatch.Nft(entity.toCoreBatch()))
            .onFailure { Timber.w(it, "SyncEntityApplier: the core did not store ${entity::class.simpleName}, skipping") }

        return Result.success(emptyList())
    }

    private suspend fun applyChatsRemoved(entity: SyncEntity.ChatsRemoved, removedAt: Long) {
        entity.contacts.forEach { accountId ->
            removeContactUseCase.recordRemoteContactRemoval(accountId = accountId, removedAt = removedAt)
        }
    }

    private suspend fun applyMessagesSkippingFailures(
        entity: SyncEntity.Messages,
        placement: SyncedMessagePlacement,
    ): Result<List<SettledPayment>> {
        entity.messages.forEach { message ->
            runCancellableCatching {
                applyRemoteChatMessageUseCase.apply(message, placement)
            }.onFailure { error ->
                Timber.w(error, "SyncEntityApplier: failed to apply a message from ${message.peerAccountId} — skipping")
            }
        }

        return Result.success(emptyList())
    }

    private inline fun applyWithoutWaitingPayments(block: () -> Unit): Result<List<SettledPayment>> =
        runCancellableCatching(block).withoutWaitingPayments()

    private suspend fun applyCatching(block: suspend () -> Result<Unit>): Result<List<SettledPayment>> =
        runCancellableCatching { block() }
            .flatMap { it }
            .onFailure { currentCoroutineContext().ensureActive() }
            .withoutWaitingPayments()

    private fun Result<Unit>.withoutWaitingPayments(): Result<List<SettledPayment>> = map { emptyList() }
}
