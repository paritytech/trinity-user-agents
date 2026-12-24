package io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer

import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import kotlinx.coroutines.flow.StateFlow

interface DeviceTransferReceiverCoordinator {
    val state: StateFlow<DeviceTransferState>

    fun start()

    fun cancel()

    context(diagnostics: StalenessReportCollector)
    suspend fun activateWithoutTransfer(): Result<Unit>
}
