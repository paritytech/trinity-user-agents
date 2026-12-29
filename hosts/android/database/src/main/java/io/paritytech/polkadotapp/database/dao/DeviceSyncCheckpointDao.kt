package io.paritytech.polkadotapp.database.dao

import androidx.room.Dao
import androidx.room.Query
import androidx.room.Upsert
import io.paritytech.polkadotapp.database.model.DeviceSyncCheckpointLocal

@Dao
interface DeviceSyncCheckpointDao {
    @Query("SELECT outgoingUpdateTime FROM device_sync_checkpoints WHERE deviceStatementAccountId = :deviceStatementAccountId")
    suspend fun getOutgoingUpdateTime(deviceStatementAccountId: ByteArray): Long?

    @Upsert(entity = DeviceSyncCheckpointLocal::class)
    suspend fun saveOutgoingUpdateTime(checkpoint: DeviceSyncCheckpointLocal.OutgoingUpdateTime)

    @Query("SELECT lastSyncOfferId FROM device_sync_checkpoints WHERE deviceStatementAccountId = :deviceStatementAccountId")
    suspend fun getLastSyncOfferId(deviceStatementAccountId: ByteArray): String?

    @Upsert(entity = DeviceSyncCheckpointLocal::class)
    suspend fun saveLastSyncOfferId(checkpoint: DeviceSyncCheckpointLocal.LastSyncOfferId)

    @Query("DELETE FROM device_sync_checkpoints WHERE deviceStatementAccountId = :deviceStatementAccountId")
    suspend fun delete(deviceStatementAccountId: ByteArray)
}
