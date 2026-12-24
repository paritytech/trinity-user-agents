package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ChatStateSyncUseCase
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.CoinageStateSyncUseCase
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.ChatStateEntityCollector.Companion.NOTHING_SYNCED_CHECKPOINT
import javax.inject.Inject
import kotlin.time.Instant

class CoinageStateEntityCollector @Inject constructor(
    private val coinageStateSyncUseCase: CoinageStateSyncUseCase,
    private val chatStateSyncUseCase: ChatStateSyncUseCase,
) : SyncEntityCollector {
    override suspend fun collect(checkpoint: Instant): List<SyncEntity> {
        val changedAfter = checkpoint.takeIf { it != NOTHING_SYNCED_CHECKPOINT }
        val coins = coinageStateSyncUseCase.getHandedOffCoins(committedAfter = changedAfter)
        val payments = chatStateSyncUseCase.getSettledPayments(processedAfter = changedAfter)

        return listOfNotNull(
            coins.takeIf { it.isNotEmpty() }?.let(SyncEntity::CoinsHandedOff),
            payments.takeIf { it.isNotEmpty() }?.let(SyncEntity::CoinageMessagesStatusUpdated),
        )
    }
}
