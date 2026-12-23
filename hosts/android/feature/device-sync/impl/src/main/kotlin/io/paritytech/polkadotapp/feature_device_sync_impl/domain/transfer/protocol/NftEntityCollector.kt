package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol

import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.encodedSize
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncEntity
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.toSyncEntities
import io.paritytech.polkadotapp.feature_products_api.domain.deviceTransfer.CoreDeviceTransferUseCase
import timber.log.Timber
import uniffi.truapi.CoreDeviceTransferBatch
import uniffi.truapi.CoreDeviceTransferEntityKey
import uniffi.truapi.DeviceTransferNftBatch
import uniffi.truapi.TransferredCheque
import javax.inject.Inject

class NftEntityCollector @Inject constructor(
    private val coreDeviceTransferUseCase: CoreDeviceTransferUseCase,
) {
    /** All NFT data of this phone, or nothing when the core cannot read it: the chats and coins must still move. */
    suspend fun collect(maxItemSize: InformationSize): List<SyncEntity> {
        return coreDeviceTransferUseCase.export(CoreDeviceTransferEntityKey.NFT)
            .map { it.toNftEntities(maxItemSize) }
            .onFailure { Timber.e(it, "Device transfer: the core did not export NFT data, continuing without it") }
            .getOrDefault(emptyList())
    }

    private fun CoreDeviceTransferBatch.toNftEntities(maxItemSize: InformationSize): List<SyncEntity> = when (this) {
        is CoreDeviceTransferBatch.Nft -> v1.withoutChequesOver(maxItemSize).toSyncEntities()
    }

    private fun DeviceTransferNftBatch.withoutChequesOver(maxSize: InformationSize): DeviceTransferNftBatch {
        val (sendable, oversized) = cheques.partition { it.encodedSize() <= maxSize }
        if (oversized.isNotEmpty()) Timber.w("Device transfer: left out ${oversized.size} cheques larger than one message")
        return copy(cheques = sendable)
    }

    private fun TransferredCheque.encodedSize(): InformationSize = SyncEntity.NftCheques(listOf(this)).encodedSize()
}
