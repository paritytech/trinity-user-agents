package io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer

import io.novasama.substrate_sdk_android.extensions.toHexString
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.common.data.storage.preferences.edit
import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import javax.inject.Inject
import kotlin.time.Instant

class DeviceTransferCheckpointStorage @Inject constructor(
    private val preferences: Preferences,
) {
    fun getCheckpoint(senderInstallationId: DataByteArray): Instant? {
        val savedSenderInstallationId = preferences.getString(KEY_SENDER_INSTALLATION_ID)

        return Instant.fromEpochMilliseconds(preferences.getLong(KEY_TIME_POINT, 0L))
            .takeIf { savedSenderInstallationId == senderInstallationId.value.toHexString() }
    }

    fun saveCheckpoint(senderInstallationId: DataByteArray, timePoint: Instant) {
        preferences.edit {
            putString(KEY_SENDER_INSTALLATION_ID, senderInstallationId.value.toHexString())
            putLong(KEY_TIME_POINT, timePoint.toEpochMilliseconds())
        }
    }

    fun clear() {
        preferences.removeField(KEY_SENDER_INSTALLATION_ID)
        preferences.removeField(KEY_TIME_POINT)
    }

    private companion object {
        const val KEY_SENDER_INSTALLATION_ID = "device_transfer_checkpoint_sender_installation_id"
        const val KEY_TIME_POINT = "device_transfer_checkpoint_time_point"
    }
}
