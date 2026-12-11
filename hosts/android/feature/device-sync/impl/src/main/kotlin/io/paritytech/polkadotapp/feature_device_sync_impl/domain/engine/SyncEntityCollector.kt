package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SyncEntityScale
import kotlin.time.Instant

interface SyncEntityCollector {
    suspend fun collect(checkpoint: Instant): List<SyncEntityScale>
}

suspend fun List<SyncEntityCollector>.collectAll(checkpoint: Instant): List<SyncEntityScale> {
    return flatMap { collector -> collector.collect(checkpoint) }
}
