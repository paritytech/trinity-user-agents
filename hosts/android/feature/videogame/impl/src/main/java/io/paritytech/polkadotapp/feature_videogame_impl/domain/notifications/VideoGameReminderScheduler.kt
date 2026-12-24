package io.paritytech.polkadotapp.feature_videogame_impl.domain.notifications

import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.domain.model.Timestamp
import uniffi.truapi.ProductId
import javax.inject.Inject

interface VideoGameReminderScheduler {
    fun scheduleProductGameStart(productId: ProductId, gameStartMillis: Timestamp)
    fun cancelProductGameStart(productId: ProductId)
}

class RealVideoGameReminderScheduler @Inject constructor(
    private val alarms: GameReminderAlarms,
    private val timeProvider: TimeProvider,
) : VideoGameReminderScheduler {
    override fun scheduleProductGameStart(productId: ProductId, gameStartMillis: Timestamp) {
        // Rings at the start itself.
        if (gameStartMillis <= timeProvider.now().toEpochMilliseconds()) {
            alarms.cancel(productId)
            return
        }

        alarms.set(productId, gameStartMillis, exact = alarms.canRingExactly())
    }

    override fun cancelProductGameStart(productId: ProductId) = alarms.cancel(productId)
}
