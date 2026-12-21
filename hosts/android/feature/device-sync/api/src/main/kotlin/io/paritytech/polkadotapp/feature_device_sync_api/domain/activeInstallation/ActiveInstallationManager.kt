package io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation

import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import kotlinx.coroutines.flow.StateFlow

interface ActiveInstallationManager {
    val status: StateFlow<InstallationStatus>

    context(diagnostics: StalenessReportCollector)
    suspend fun activateThisInstallation(): Result<Unit>

    suspend fun followActiveInstallation()

    fun clearSavedStatus()
}
