package io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.annotations.FixedLength
import kotlinx.serialization.Serializable

@Serializable
class NftPurseScale(
    val id: UInt,
    val name: String,
    val ownerTag: ByteArray,
    val highestIndices: List<NftHighestItemIndexScale>,
)

@Serializable
class NftHighestItemIndexScale(
    @FixedLength(32)
    val installationId: ByteArray,
    val index: UInt,
)

@Serializable
class NftHandoffScale(
    val purseId: UInt,
    @FixedLength(32)
    val installationId: ByteArray,
    val itemIndex: UInt,
    val handoffTag: ByteArray,
    val revision: NftRevisionScale?,
)

@Serializable
class NftRevisionScale(
    val instance: ULong,
    val stateNonce: ULong,
)

@Serializable
class NftChequeScale(
    val creator: String,
    val purseId: UInt,
    val createdAt: ULong,
    val destination: ByteArray,
    val cheque: ByteArray,
)
