package io.paritytech.polkadotapp.feature_device_sync_impl.data.mappers

import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.NftChequeScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.NftHandoffScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.NftHighestItemIndexScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.NftPurseScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.NftRevisionScale
import timber.log.Timber
import uniffi.truapi.HighestItemIndex
import uniffi.truapi.InstanceRevision
import uniffi.truapi.ItemSlot
import uniffi.truapi.ProductId
import uniffi.truapi.PurseRecord
import uniffi.truapi.TransferredCheque
import uniffi.truapi.TransferredHandoff
import uniffi.truapi.TransferredPurse

fun TransferredPurse.toScale() = NftPurseScale(
    id = record.id,
    name = record.name,
    ownerTag = record.tag,
    highestIndices = highestIndices.map { NftHighestItemIndexScale(installationId = it.installation, index = it.index) },
)

fun NftPurseScale.toDomain() = TransferredPurse(
    record = PurseRecord(id = id, name = name, tag = ownerTag),
    highestIndices = highestIndices.map { HighestItemIndex(installation = it.installationId, index = it.index) },
)

fun TransferredHandoff.toScale() = NftHandoffScale(
    purseId = slot.purse,
    installationId = slot.installation,
    itemIndex = slot.index,
    handoffTag = tag,
    revision = revision?.let { NftRevisionScale(instance = it.instance, stateNonce = it.stateNonce) },
)

fun NftHandoffScale.toDomain() = TransferredHandoff(
    slot = ItemSlot(purse = purseId, installation = installationId, index = itemIndex),
    tag = handoffTag,
    revision = revision?.let { InstanceRevision(instance = it.instance, stateNonce = it.stateNonce) },
)

fun TransferredCheque.toScale() = NftChequeScale(
    creator = creator.value,
    purseId = from,
    createdAt = createdAt,
    destination = destination,
    cheque = cheque,
)

fun NftChequeScale.toDomainOrNull(): TransferredCheque? {
    val creatorId = ProductId.parse(creator)
        .onFailure { Timber.w(it, "NftEntityMappers: skipped a cheque with an invalid creator $creator") }
        .getOrNull() ?: return null

    return TransferredCheque(creator = creatorId, from = purseId, createdAt = createdAt, destination = destination, cheque = cheque)
}
