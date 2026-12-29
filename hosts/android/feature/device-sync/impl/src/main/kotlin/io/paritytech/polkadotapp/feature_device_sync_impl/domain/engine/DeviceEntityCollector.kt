package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.domain.model.requireX25519PublicKey
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import kotlinx.coroutines.flow.first
import uniffi.truapi.PairedHost
import javax.inject.Inject
import kotlin.time.Instant

class DeviceEntityCollector @Inject constructor(
    private val pairedHosts: PairedHosts,
) : SyncEntityCollector {
    override suspend fun collect(checkpoint: Instant): List<SyncEntity> = listOfNotNull(collectDevices(checkpoint))

    private suspend fun collectDevices(checkpoint: Instant): SyncEntity.Devices? {
        // The core dates a pairing to the second, so one from the checkpoint's own second is sent again, not missed.
        val devices = pairedHosts.observe().first()
            .filter { it.pairedAt.toLong() >= checkpoint.epochSeconds }
        return devices.takeIf { it.isNotEmpty() }
            ?.let { SyncEntity.Devices(it.map(PairedHost::toSyncedDevice)) }
    }
}

private fun PairedHost.toSyncedDevice(): SyncedDevice {
    return SyncedDevice(
        statementAccountId = peer.statementAccountId.intoAccountId(),
        encryptionPublicKey = peer.encryptionPublicKey.requireX25519PublicKey(),
        lastUpdate = Instant.fromEpochSeconds(pairedAt.toLong()),
    )
}
