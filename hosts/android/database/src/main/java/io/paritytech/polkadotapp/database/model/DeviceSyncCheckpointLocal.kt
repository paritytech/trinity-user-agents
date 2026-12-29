package io.paritytech.polkadotapp.database.model

import androidx.room.Entity
import androidx.room.PrimaryKey

@Entity(tableName = "device_sync_checkpoints")
class DeviceSyncCheckpointLocal(
    @PrimaryKey val deviceStatementAccountId: ByteArray,
    val outgoingUpdateTime: Long?,
    val lastSyncOfferId: String?,
) {
    class OutgoingUpdateTime(
        val deviceStatementAccountId: ByteArray,
        val outgoingUpdateTime: Long,
    )

    class LastSyncOfferId(
        val deviceStatementAccountId: ByteArray,
        val lastSyncOfferId: String,
    )
}
