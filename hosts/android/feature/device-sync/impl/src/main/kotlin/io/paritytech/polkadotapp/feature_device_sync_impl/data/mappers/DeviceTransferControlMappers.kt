package io.paritytech.polkadotapp.feature_device_sync_impl.data.mappers

import io.paritytech.polkadotapp.common.domain.model.X25519PrivateKey
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.AbortReasonScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.DeviceTransferControlScale
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferAbortReason
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferControl

fun DeviceTransferControl.toScale(): DeviceTransferControlScale = when (this) {
    is DeviceTransferControl.SenderStarted -> DeviceTransferControlScale.SenderStarted(deviceKey.bytes.value, totalChanges.toUInt())
    DeviceTransferControl.SenderCompleted -> DeviceTransferControlScale.SenderCompleted
    DeviceTransferControl.ReceiverCompleted -> DeviceTransferControlScale.ReceiverCompleted
    is DeviceTransferControl.Abort -> DeviceTransferControlScale.Abort(reason.toScale())
    is DeviceTransferControl.Resume -> DeviceTransferControlScale.Resume(fromTimePoint?.toTimePointScale())
}

fun DeviceTransferControlScale.toDomain(): DeviceTransferControl = when (this) {
    is DeviceTransferControlScale.SenderStarted ->
        DeviceTransferControl.SenderStarted(X25519PrivateKey.fromDerivedBytes(deviceEncryptionKey), totalChanges.toInt())

    DeviceTransferControlScale.SenderCompleted -> DeviceTransferControl.SenderCompleted
    DeviceTransferControlScale.ReceiverCompleted -> DeviceTransferControl.ReceiverCompleted
    is DeviceTransferControlScale.Abort -> DeviceTransferControl.Abort(reason.toDomain())
    is DeviceTransferControlScale.Resume -> DeviceTransferControl.Resume(fromTimePoint?.toTimePointInstant())
}

private fun DeviceTransferAbortReason.toScale(): AbortReasonScale = when (this) {
    DeviceTransferAbortReason.USER_CANCELLED -> AbortReasonScale.USER_CANCELLED
    DeviceTransferAbortReason.INTERNAL_ERROR -> AbortReasonScale.INTERNAL_ERROR
}

private fun AbortReasonScale.toDomain(): DeviceTransferAbortReason = when (this) {
    AbortReasonScale.USER_CANCELLED -> DeviceTransferAbortReason.USER_CANCELLED
    AbortReasonScale.INTERNAL_ERROR -> DeviceTransferAbortReason.INTERNAL_ERROR
}
