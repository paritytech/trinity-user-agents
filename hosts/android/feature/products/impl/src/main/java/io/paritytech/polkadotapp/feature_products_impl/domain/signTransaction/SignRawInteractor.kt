package io.paritytech.polkadotapp.feature_products_impl.domain.signTransaction

import dagger.assisted.Assisted
import dagger.assisted.AssistedFactory
import dagger.assisted.AssistedInject
import io.novasama.substrate_sdk_android.extensions.toHexString
import io.paritytech.polkadotapp.feature_products_impl.model.signing.RawPayloadContent

class SignRawInteractor @AssistedInject constructor(
    @Assisted private val type: RawPayloadContent,
    @Assisted private val signingSource: ProductSigningSource,
) : TransactionSignInteractor {
    @AssistedFactory
    interface Factory {
        fun create(type: RawPayloadContent, signingSource: ProductSigningSource): SignRawInteractor
    }

    override val account get() = signingSource.resolveAccount()

    override suspend fun parseSigningContent(): Result<ParsedSigningContent> = runCatching {
        ParsedSigningContent.Raw
    }

    override suspend fun humanReadableRepresentation(): Result<String> = runCatching {
        when (val type = type) {
            is RawPayloadContent.Bytes -> formatSigningBytes(type.data)
            is RawPayloadContent.Payload -> type.data
        }
    }

    private fun formatSigningBytes(bytes: ByteArray): String {
        return runCatching { bytes.decodeToString(throwOnInvalidSequence = true) }
            .getOrElse { bytes.toHexString(withPrefix = true) }
    }
}
