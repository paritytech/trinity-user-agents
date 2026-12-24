package io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer

import kotlin.time.Instant

typealias DeviceTransferRequestId = String

data class DeviceTransferRequest(
    val requestId: DeviceTransferRequestId,
    val deviceModel: String,
    val operatingSystem: String,
    val createdAt: Instant,
)
