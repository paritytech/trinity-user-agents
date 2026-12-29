package io.paritytech.polkadotapp.feature_sso_impl.data

import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.database.dao.DeviceSyncCheckpointDao
import io.paritytech.polkadotapp.database.model.DeviceSyncCheckpointLocal
import io.paritytech.polkadotapp.feature_sso_api.domain.OwnDevicesJournal
import javax.inject.Inject

class RealOwnDevicesJournal @Inject constructor(
    private val checkpointDao: DeviceSyncCheckpointDao,
) : OwnDevicesJournal {
    override suspend fun getOutgoingUpdateTime(deviceStatementAccountId: AccountId): Long? {
        return checkpointDao.getOutgoingUpdateTime(deviceStatementAccountId.value)
    }

    override suspend fun updateOutgoingUpdateTime(deviceStatementAccountId: AccountId, timePoint: Long) {
        checkpointDao.saveOutgoingUpdateTime(
            DeviceSyncCheckpointLocal.OutgoingUpdateTime(deviceStatementAccountId.value, timePoint)
        )
    }

    override suspend fun getLastSyncOfferId(deviceStatementAccountId: AccountId): String? {
        return checkpointDao.getLastSyncOfferId(deviceStatementAccountId.value)
    }

    override suspend fun saveLastSyncOfferId(deviceStatementAccountId: AccountId, offerId: String) {
        checkpointDao.saveLastSyncOfferId(
            DeviceSyncCheckpointLocal.LastSyncOfferId(deviceStatementAccountId.value, offerId)
        )
    }

    override suspend fun forget(deviceStatementAccountId: AccountId) {
        checkpointDao.delete(deviceStatementAccountId.value)
    }
}
