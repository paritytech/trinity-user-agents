package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol

import io.paritytech.polkadotapp.common.domain.model.X25519PrivateKey
import kotlin.time.Instant

sealed interface DeviceTransferControl {
    class SenderStarted(val deviceKey: X25519PrivateKey, val totalChanges: Int) : DeviceTransferControl

    data object SenderCompleted : DeviceTransferControl

    data object ReceiverCompleted : DeviceTransferControl

    class Abort(val reason: DeviceTransferAbortReason) : DeviceTransferControl

    class Resume(val fromTimePoint: Instant?) : DeviceTransferControl
}
