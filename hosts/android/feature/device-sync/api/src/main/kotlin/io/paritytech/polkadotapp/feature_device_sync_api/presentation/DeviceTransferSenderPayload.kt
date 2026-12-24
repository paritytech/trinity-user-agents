package io.paritytech.polkadotapp.feature_device_sync_api.presentation

import android.os.Parcelable
import kotlinx.parcelize.Parcelize

@Parcelize
class DeviceTransferSenderPayload(
    val deviceModel: String,
    val operatingSystem: String,
) : Parcelable
