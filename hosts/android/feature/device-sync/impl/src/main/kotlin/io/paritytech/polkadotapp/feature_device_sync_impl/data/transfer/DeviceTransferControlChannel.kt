package io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.encodeToByteArray
import io.paritytech.polkadotapp.common.utils.decodeFromByteArrayCatching
import io.paritytech.polkadotapp.feature_device_sync_impl.data.mappers.toDomain
import io.paritytech.polkadotapp.feature_device_sync_impl.data.mappers.toScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.DeviceTransferControlScale
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferControl
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransport
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.mapNotNull
import timber.log.Timber

private const val DEVICE_TRANSFER_USE_CASE = "deviceTransfer"

suspend fun DataTransport.sendControl(control: DeviceTransferControl) {
    send(DEVICE_TRANSFER_USE_CASE, BinaryScale.encodeToByteArray<DeviceTransferControlScale>(control.toScale()))
}

fun DataTransport.subscribeControls(): Flow<DeviceTransferControl> {
    return subscribeMessages(DEVICE_TRANSFER_USE_CASE).mapNotNull { payload ->
        BinaryScale.decodeFromByteArrayCatching<DeviceTransferControlScale>(payload)
            .onFailure { Timber.w(it, "Device transfer: failed to decode a control message") }
            .getOrNull()
            ?.toDomain()
    }
}
