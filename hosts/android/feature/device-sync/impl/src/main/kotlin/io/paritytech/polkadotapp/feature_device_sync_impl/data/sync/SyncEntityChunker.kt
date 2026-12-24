package io.paritytech.polkadotapp.feature_device_sync_impl.data.sync

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.encodeToByteArray
import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.bytes
import io.paritytech.polkadotapp.feature_device_sync_impl.data.mappers.toScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SyncEntityScale
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncEntity

/** Splits a snapshot into batches of at most [maxPayloadSize] encoded entities, keeping their order. */
class SyncEntityChunker(private val maxPayloadSize: InformationSize) {
    fun chunk(entities: List<SyncEntity>): List<List<SyncEntity>> {
        val pieces = entities.flatMap(::splitOversized)
        return greedyPack(pieces) { it.encodedSize() }
    }

    private fun splitOversized(entity: SyncEntity): List<SyncEntity> {
        if (entity.encodedSize() <= maxPayloadSize) return listOf(entity)

        return when (entity) {
            is SyncEntity.Devices -> splitItems(entity.devices, SyncEntity::Devices)
            is SyncEntity.ChatsAdded -> splitItems(entity.contacts, SyncEntity::ChatsAdded)
            is SyncEntity.ChatsRemoved -> splitItems(entity.contacts, SyncEntity::ChatsRemoved)
            is SyncEntity.Messages -> splitItems(entity.messages, SyncEntity::Messages)
            is SyncEntity.ChatsBlocked -> splitItems(entity.states, SyncEntity::ChatsBlocked)
            is SyncEntity.IncomingRequestsAdded -> splitItems(entity.requests, SyncEntity::IncomingRequestsAdded)
            is SyncEntity.IncomingRequestsStatusUpdated -> splitItems(entity.updates, SyncEntity::IncomingRequestsStatusUpdated)
            is SyncEntity.OutgoingRequestsAdded -> splitItems(entity.requests, SyncEntity::OutgoingRequestsAdded)
            is SyncEntity.OutgoingRequestsStatusUpdated -> splitItems(entity.updates, SyncEntity::OutgoingRequestsStatusUpdated)
            is SyncEntity.ContactDevicesChanged -> splitItems(entity.changes, SyncEntity::ContactDevicesChanged)
            is SyncEntity.CoinsHandedOff -> splitItems(entity.coins, SyncEntity::CoinsHandedOff)
            is SyncEntity.CoinageMessagesStatusUpdated -> splitItems(entity.payments, SyncEntity::CoinageMessagesStatusUpdated)
            is SyncEntity.ChatsSeenStateUpdated -> splitItems(entity.states, SyncEntity::ChatsSeenStateUpdated)
            is SyncEntity.NftPurses -> splitItems(entity.purses, SyncEntity::NftPurses)
            is SyncEntity.NftHandoffs -> splitItems(entity.handoffs, SyncEntity::NftHandoffs)
            is SyncEntity.NftCheques -> splitItems(entity.cheques, SyncEntity::NftCheques)
        }
    }

    private fun <T> splitItems(items: List<T>, toEntity: (List<T>) -> SyncEntity): List<SyncEntity> {
        return greedyPack(items) { toEntity(listOf(it)).encodedSize() }.map(toEntity)
    }

    // An item larger than the budget still gets a batch of its own.
    private inline fun <T> greedyPack(items: List<T>, sizeOf: (T) -> InformationSize): List<List<T>> {
        val batches = mutableListOf<List<T>>()
        var current = mutableListOf<T>()
        var currentSize = InformationSize.ZERO

        for (item in items) {
            val size = sizeOf(item)
            if (current.isNotEmpty() && currentSize + size > maxPayloadSize) {
                batches.add(current)
                current = mutableListOf()
                currentSize = InformationSize.ZERO
            }
            current.add(item)
            currentSize += size
        }

        if (current.isNotEmpty()) batches.add(current)

        return batches
    }
}

fun SyncEntity.encodedSize(): InformationSize = BinaryScale.encodeToByteArray<SyncEntityScale>(toScale()).size.bytes
