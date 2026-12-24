package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol

import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.common.utils.getOrEmpty
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.encodedSize
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncEntity
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.toSyncEntities
import io.paritytech.polkadotapp.feature_products_api.domain.deviceTransfer.CoreDeviceTransferUseCase
import timber.log.Timber
import uniffi.truapi.CoreDeviceTransferBatch
import uniffi.truapi.CoreDeviceTransferEntityKey
import uniffi.truapi.DeviceTransferNftBatch
import javax.inject.Inject

class NftEntityCollector @Inject constructor(
    private val coreDeviceTransferUseCase: CoreDeviceTransferUseCase,
) {
    // Returns nothing when the core cannot export, because the chats and coins must still move.
    suspend fun collect(maxItemSize: InformationSize): List<SyncEntity> {
        return coreDeviceTransferUseCase.export(CoreDeviceTransferEntityKey.NFT)
            .map { it.toNftEntities(maxItemSize) }
            .logFailure("Device transfer: the core did not export NFT data, continuing without it")
            .getOrEmpty()
    }

    private fun CoreDeviceTransferBatch.toNftEntities(maxItemSize: InformationSize): List<SyncEntity> = when (this) {
        is CoreDeviceTransferBatch.Nft -> v1.dropOversizedCheques(maxItemSize).toSyncEntities()
    }

    private fun DeviceTransferNftBatch.dropOversizedCheques(maxSize: InformationSize): DeviceTransferNftBatch {
        val (sendable, oversized) = cheques.partition { SyncEntity.NftCheques(listOf(it)).encodedSize() <= maxSize }
        if (oversized.isNotEmpty()) Timber.w("Device transfer: left out ${oversized.size} cheques larger than one message")
        return copy(cheques = sendable)
    }
}
