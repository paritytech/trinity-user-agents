package io.paritytech.polkadotapp.feature_device_sync_impl.domain

import uniffi.truapi.DeviceTransferNftBatch
import uniffi.truapi.HighestItemIndex
import uniffi.truapi.ItemSlot
import uniffi.truapi.ProductId
import uniffi.truapi.PurseRecord
import uniffi.truapi.TransferredCheque
import uniffi.truapi.TransferredHandoff
import uniffi.truapi.TransferredLedger
import uniffi.truapi.TransferredPurse

private val INSTALLATION_ID = ByteArray(32) { 0x22 }

internal fun nftPurse() = TransferredPurse(
    record = PurseRecord(id = 3u, name = "Tickets", tag = byteArrayOf(0x01)),
    highestIndices = listOf(HighestItemIndex(installation = INSTALLATION_ID, index = 7u)),
)

internal fun nftHandoff() = TransferredHandoff(
    slot = ItemSlot(purse = 3u, installation = INSTALLATION_ID, index = 7u),
    tag = byteArrayOf(0x02),
    revision = null,
)

internal fun nftCheque(encodedCheque: ByteArray = byteArrayOf(0x03)) = TransferredCheque(
    creator = ProductId.parse("tickets.dot").getOrThrow(),
    from = 3u,
    createdAt = 1_700_000_000_000uL,
    destination = byteArrayOf(0x04),
    cheque = encodedCheque,
)

internal fun nftBatch(cheques: List<TransferredCheque>) =
    DeviceTransferNftBatch(TransferredLedger(purses = listOf(nftPurse()), handoffs = listOf(nftHandoff())), cheques)
