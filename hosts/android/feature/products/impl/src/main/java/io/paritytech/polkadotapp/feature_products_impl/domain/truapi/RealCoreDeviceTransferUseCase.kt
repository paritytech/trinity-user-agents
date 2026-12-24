package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.utils.coerceToUnit
import io.paritytech.polkadotapp.common.utils.mapCancellableCatching
import io.paritytech.polkadotapp.feature_products_api.domain.deviceTransfer.CoreDeviceTransferUseCase
import uniffi.truapi.CoreDeviceTransferBatch
import uniffi.truapi.CoreDeviceTransferEntityKey
import javax.inject.Inject

class RealCoreDeviceTransferUseCase @Inject constructor(
    private val runtimeProvider: TrUAPIHostRuntimeProvider,
) : CoreDeviceTransferUseCase {
    override suspend fun export(key: CoreDeviceTransferEntityKey): Result<CoreDeviceTransferBatch> =
        runtimeProvider.runtime().mapCancellableCatching { it.exportDeviceTransferData(key) }

    override suspend fun apply(batch: CoreDeviceTransferBatch): Result<Unit> =
        runtimeProvider.runtime().mapCancellableCatching { it.applyDeviceTransferData(batch) }

    override suspend fun ensureCoreStarted(): Result<Unit> = runtimeProvider.runtime().coerceToUnit()
}
