package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.common.domain.model.scale.toScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.DeviceStatusScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.LocalDeviceScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SyncEntityScale
import io.paritytech.polkadotapp.feature_sso_api.domain.GetActiveSsoSessionsUseCase
import io.paritytech.polkadotapp.feature_sso_api.domain.model.ActiveSsoSession
import io.paritytech.polkadotapp.feature_sso_api.domain.model.DeviceStatus
import javax.inject.Inject
import kotlin.time.Instant

class DeviceEntityCollector @Inject constructor(
    private val getActiveSsoSessionsUseCase: GetActiveSsoSessionsUseCase,
) : SyncEntityCollector {
    override suspend fun collect(checkpoint: Instant): List<SyncEntityScale> = listOfNotNull(collectDevices(checkpoint))

    private suspend fun collectDevices(checkpoint: Instant): SyncEntityScale.Devices? {
        val checkpointMillis = checkpoint.toEpochMilliseconds()
        val devices = getActiveSsoSessionsUseCase.getSessions()
            .filter { it.status == DeviceStatus.ACTIVE && it.lastUpdate > checkpointMillis }
        return devices.takeIf { it.isNotEmpty() }
            ?.let { SyncEntityScale.Devices(it.map(ActiveSsoSession::toLocalDeviceScale)) }
    }
}

private fun ActiveSsoSession.toLocalDeviceScale(): LocalDeviceScale {
    return LocalDeviceScale(
        statementAccountId = statementAccountId.value,
        encryptionPublicKey = encryptionPublicKey.toScale(),
        status = DeviceStatusScale.ACTIVE,
        lastUpdate = lastUpdate.toULong(),
    )
}
