package io.paritytech.polkadotapp.feature_settings_impl.domain.deviceDetails

import io.paritytech.polkadotapp.common.utils.coerceToUnit
import io.paritytech.polkadotapp.common.utils.flatRecover
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import io.paritytech.polkadotapp.feature_sso_api.domain.deviceId
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import uniffi.truapi.PairedHost
import uniffi.truapi.UnpairHostException
import javax.inject.Inject

class DeviceDetailsInteractor @Inject constructor(
    private val pairedHosts: PairedHosts,
) {
    fun observeDevice(deviceId: String): Flow<PairedHost?> {
        return pairedHosts.observe().map { hosts ->
            hosts.firstOrNull { it.deviceId == deviceId }
        }
    }

    suspend fun removeDevice(device: PairedHost): Result<Unit> {
        // A device that disconnected while its removal was being confirmed is removed already.
        return pairedHosts.unpair(device.peer).coerceToUnit()
            .flatRecover { failure ->
                if (failure is UnpairHostException.NotPaired) Result.success(Unit) else Result.failure(failure)
            }
            .logFailure("Failed to remove paired host")
    }
}
