package io.paritytech.polkadotapp.feature_sso_impl.data.model.scale.session

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.decodeFromByteArray
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.EncodedMessage
import kotlinx.serialization.Serializable

@Serializable
class AlwaysDecodableSsoMessagePart(
    val id: String,
)

fun EncodedMessage.decodeAlwaysDecodableSsoMessagePart(): Result<AlwaysDecodableSsoMessagePart> {
    return runCatching { BinaryScale.decodeFromByteArray<AlwaysDecodableSsoMessagePart>(this) }
}
