package io.paritytech.polkadotapp.feature_device_sync_impl.domain.deviceTransfer.installationCheck

import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.InstallationStatus
import kotlinx.coroutines.flow.first
import javax.inject.Inject

class InstallationCheckInteractor @Inject constructor(
    private val activeInstallationManager: ActiveInstallationManager,
) {
    suspend fun awaitSettledStatus(): InstallationStatus {
        return activeInstallationManager.status.first { it != InstallationStatus.Unknown }
    }
}
