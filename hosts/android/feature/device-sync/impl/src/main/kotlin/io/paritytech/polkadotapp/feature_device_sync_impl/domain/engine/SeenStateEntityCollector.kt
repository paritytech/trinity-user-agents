package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ChatStateSyncUseCase
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.ChatStateEntityCollector.Companion.NOTHING_SYNCED_CHECKPOINT
import javax.inject.Inject
import kotlin.time.Instant

class SeenStateEntityCollector @Inject constructor(
    private val chatStateSyncUseCase: ChatStateSyncUseCase,
) : SyncEntityCollector {
    override suspend fun collect(checkpoint: Instant): List<SyncEntity> {
        val states = chatStateSyncUseCase.getSeenStates(updatedAfter = checkpoint.takeIf { it != NOTHING_SYNCED_CHECKPOINT })

        return listOfNotNull(states.takeIf { it.isNotEmpty() }?.let(SyncEntity::ChatsSeenStateUpdated))
    }
}
