package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import dagger.Lazy
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallation
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationState
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationStateProvider
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.InstallationStatus
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import javax.inject.Inject
import uniffi.truapi.ActiveInstallation as CoreActiveInstallation
import uniffi.truapi.InstallationStatus as CoreInstallationStatus

class CoreInstallationStatusProvider @Inject constructor(
    // These are lazy because both depend on the device key, which comes from the runtime that needs this status.
    private val stateProvider: Lazy<ActiveInstallationStateProvider>,
    private val installationManager: Lazy<ActiveInstallationManager>,
) {
    suspend fun awaitCurrent(): CoreInstallationStatus = observe().first()

    fun observe(): Flow<CoreInstallationStatus> {
        return combine(stateProvider.get().observeState(), installationManager.get().status, ::coreStatusOrNull)
            .filterNotNull()
            .distinctUntilChanged()
    }

    private fun coreStatusOrNull(state: ActiveInstallationState, status: InstallationStatus): CoreInstallationStatus? = when (state) {
        ActiveInstallationState.UNKNOWN -> CoreInstallationStatus.Unknown
        ActiveInstallationState.THIS_INSTALLATION -> CoreInstallationStatus.Active
        ActiveInstallationState.HANDING_OVER_TO_ANOTHER_INSTALLATION -> CoreInstallationStatus.HandingOver
        ActiveInstallationState.NOT_THIS_INSTALLATION -> status.toCoreInactiveOrNull()
    }

    // The state follows the status a moment later, so an outdated state can come with a status that is active again.
    private fun InstallationStatus.toCoreInactiveOrNull(): CoreInstallationStatus? = when (this) {
        is InstallationStatus.Inactive -> CoreInstallationStatus.Inactive(activeInstallation.toCore())
        InstallationStatus.Unreadable -> CoreInstallationStatus.Inactive(null)
        InstallationStatus.Active, InstallationStatus.Unknown -> null
    }

    private fun ActiveInstallation.toCore() = CoreActiveInstallation(
        installationId = installationId.value,
        deviceModel = deviceModel,
        operatingSystem = operatingSystem,
        activatedAt = activatedAt.toEpochMilliseconds().toULong(),
    )
}
