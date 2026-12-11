package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.feature_sso_api.domain.GetActiveSsoSessionsUseCase
import io.paritytech.polkadotapp.feature_sso_api.domain.model.ActiveSsoSession
import io.paritytech.polkadotapp.feature_sso_api.domain.model.DeviceStatus
import javax.inject.Inject
import kotlin.time.Instant

class DeviceEntityCollector @Inject constructor(
    private val getActiveSsoSessionsUseCase: GetActiveSsoSessionsUseCase,
) : SyncEntityCollector {
    override suspend fun collect(checkpoint: Instant): List<SyncEntity> = listOfNotNull(collectDevices(checkpoint))

    private suspend fun collectDevices(checkpoint: Instant): SyncEntity.Devices? {
        val checkpointMillis = checkpoint.toEpochMilliseconds()
        val devices = getActiveSsoSessionsUseCase.getSessions()
            .filter { it.status == DeviceStatus.ACTIVE && it.lastUpdate > checkpointMillis }
        return devices.takeIf { it.isNotEmpty() }
            ?.let { SyncEntity.Devices(it.map(ActiveSsoSession::toSyncedDevice)) }
    }
}

private fun ActiveSsoSession.toSyncedDevice(): SyncedDevice {
    return SyncedDevice(
        statementAccountId = statementAccountId,
        encryptionPublicKey = encryptionPublicKey,
        lastUpdate = Instant.fromEpochMilliseconds(lastUpdate),
    )
}
