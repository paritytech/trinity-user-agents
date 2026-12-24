package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import kotlin.time.Instant

interface SyncEntityCollector {
    suspend fun collect(checkpoint: Instant): List<SyncEntity>
}

suspend fun List<SyncEntityCollector>.collectAll(checkpoint: Instant): List<SyncEntity> {
    return flatMap { collector -> collector.collect(checkpoint) }
}
