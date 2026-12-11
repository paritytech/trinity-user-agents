package io.paritytech.polkadotapp.feature_device_sync_impl.data.sync

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.encodeToByteArray
import io.paritytech.polkadotapp.common.utils.decodeFromByteArrayCatching
import io.paritytech.polkadotapp.feature_device_sync_impl.data.mappers.toDomain
import io.paritytech.polkadotapp.feature_device_sync_impl.data.mappers.toScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SyncEntityScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SyncMessageScale
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncMessage
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransport
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.mapNotNull
import timber.log.Timber

private const val SYNC_USE_CASE = "device-sync"

suspend fun DataTransport.sendSyncMessage(message: SyncMessage) {
    val scale = message.toScale()
    scale.logMessages("Sync messages sent")
    send(SYNC_USE_CASE, BinaryScale.encodeToByteArray<SyncMessageScale>(scale))
}

fun DataTransport.subscribeSyncMessages(): Flow<SyncMessage> {
    return subscribeMessages(SYNC_USE_CASE).mapNotNull { payload ->
        BinaryScale.decodeFromByteArrayCatching<SyncMessageScale>(payload)
            .onFailure { Timber.w(it, "Device sync: failed to decode a sync message") }
            .getOrNull()
            ?.also { it.logMessages("Sync messages received") }
            ?.toDomain()
    }
}

private fun SyncMessageScale.logMessages(label: String) {
    val update = (this as? SyncMessageScale.Update)?.update ?: return
    val messages = update.entities.filterIsInstance<SyncEntityScale.Messages>().flatMap { it.messages }
    if (messages.isEmpty()) return

    Timber.d("%s in update id=%s (%d):\n%s", label, update.id, messages.size, messages.joinToString("\n") { it.logMessage() })
}
