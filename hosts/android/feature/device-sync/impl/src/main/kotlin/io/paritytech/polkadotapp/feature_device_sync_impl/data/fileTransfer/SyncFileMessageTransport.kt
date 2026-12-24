package io.paritytech.polkadotapp.feature_device_sync_impl.data.fileTransfer

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.encodeToByteArray
import io.paritytech.polkadotapp.common.utils.decodeFromByteArrayCatching
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_device_sync_impl.data.mappers.toDomain
import io.paritytech.polkadotapp.feature_device_sync_impl.data.mappers.toScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SyncFileMessageScale
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.SyncFileMessage
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransport
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.mapNotNull
import timber.log.Timber

internal const val SYNC_FILE_USE_CASE = "device-sync-file"

class SyncFileMessageTransport(
    private val dataTransport: DataTransport,
    private val peerLogId: String,
) {
    fun subscribeMessages(): Flow<SyncFileMessage> {
        return dataTransport.subscribeMessages(SYNC_FILE_USE_CASE).mapNotNull(::decode)
    }

    suspend fun send(message: SyncFileMessage) {
        dataTransport.send(SYNC_FILE_USE_CASE, BinaryScale.encodeToByteArray<SyncFileMessageScale>(message.toScale()))
    }

    suspend fun sendCatching(message: SyncFileMessage): Result<Unit> = runCancellableCatching { send(message) }

    private fun decode(payload: ByteArray): SyncFileMessage? {
        return BinaryScale.decodeFromByteArrayCatching<SyncFileMessageScale>(payload)
            .onFailure { Timber.w(it, "SyncFileMessageTransport: failed to decode message from $peerLogId") }
            .getOrNull()
            ?.toDomain()
    }
}
