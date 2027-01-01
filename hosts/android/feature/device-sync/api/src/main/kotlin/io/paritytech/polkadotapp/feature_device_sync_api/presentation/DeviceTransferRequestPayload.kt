package io.paritytech.polkadotapp.feature_device_sync_api.presentation

import android.os.Parcel
import android.os.Parcelable
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequestId
import kotlinx.parcelize.Parceler
import kotlinx.parcelize.Parcelize
import kotlinx.parcelize.TypeParceler
import kotlin.time.Instant

@Parcelize
@TypeParceler<Instant, InstantParceler>
class DeviceTransferRequestPayload(
    val requestId: DeviceTransferRequestId,
    val deviceModel: String,
    val operatingSystem: String,
    val createdAt: Instant,
) : Parcelable

internal object InstantParceler : Parceler<Instant> {
    override fun create(parcel: Parcel): Instant = Instant.fromEpochMilliseconds(parcel.readLong())

    override fun Instant.write(parcel: Parcel, flags: Int) {
        parcel.writeLong(toEpochMilliseconds())
    }
}
