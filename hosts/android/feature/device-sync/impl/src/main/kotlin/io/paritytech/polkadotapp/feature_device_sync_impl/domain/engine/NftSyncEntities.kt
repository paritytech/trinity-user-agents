package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import uniffi.truapi.DeviceTransferNftBatch
import uniffi.truapi.TransferredCheque
import uniffi.truapi.TransferredHandoff
import uniffi.truapi.TransferredLedger
import uniffi.truapi.TransferredPurse

/** Purses come first, because the core stores a cheque only after its purse. */
fun DeviceTransferNftBatch.toSyncEntities(): List<SyncEntity.Nft> = listOfNotNull(
    ledger.purses.takeIf { it.isNotEmpty() }?.let(SyncEntity::NftPurses),
    ledger.handoffs.takeIf { it.isNotEmpty() }?.let(SyncEntity::NftHandoffs),
    cheques.takeIf { it.isNotEmpty() }?.let(SyncEntity::NftCheques),
)

fun SyncEntity.Nft.toCoreBatch(): DeviceTransferNftBatch = when (this) {
    is SyncEntity.NftPurses -> coreBatch(purses = purses)
    is SyncEntity.NftHandoffs -> coreBatch(handoffs = handoffs)
    is SyncEntity.NftCheques -> coreBatch(cheques = cheques)
}

private fun coreBatch(
    purses: List<TransferredPurse> = emptyList(),
    handoffs: List<TransferredHandoff> = emptyList(),
    cheques: List<TransferredCheque> = emptyList(),
) = DeviceTransferNftBatch(TransferredLedger(purses, handoffs), cheques)
