package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ChatStateSyncUseCase
import javax.inject.Inject
import kotlin.time.Instant

class ChatStateEntityCollector @Inject constructor(
    private val chatStateSyncUseCase: ChatStateSyncUseCase,
) : SyncEntityCollector {
    override suspend fun collect(checkpoint: Instant): List<SyncEntity> {
        val state = chatStateSyncUseCase.getChatState(changedAfter = checkpoint.takeIf { it != NOTHING_SYNCED_CHECKPOINT })

        return listOfNotNull(
            state.pendingOutgoingRequests.takeIf { it.isNotEmpty() }?.let(SyncEntity::OutgoingRequestsAdded),
            state.blockStates.takeIf { it.isNotEmpty() }?.let(SyncEntity::ChatsBlocked),
            state.processedIncomingRequests.takeIf { it.isNotEmpty() }?.let(SyncEntity::IncomingRequestsAdded),
            state.outgoingRequestUpdates.takeIf { it.isNotEmpty() }?.let(SyncEntity::OutgoingRequestsStatusUpdated),
            state.contactDevices.takeIf { it.isNotEmpty() }?.let(SyncEntity::ContactDevicesChanged),
        )
    }

    companion object {
        val NOTHING_SYNCED_CHECKPOINT = Instant.fromEpochMilliseconds(0)
    }
}
