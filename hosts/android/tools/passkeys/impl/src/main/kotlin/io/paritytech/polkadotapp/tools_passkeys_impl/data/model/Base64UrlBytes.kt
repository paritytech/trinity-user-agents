package io.paritytech.polkadotapp.tools_passkeys_impl.data.model

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import java.util.Base64

typealias Base64UrlBytes =
    @Serializable(with = Base64UrlBytesSerializer::class)
    ByteArray

object Base64UrlBytesSerializer : KSerializer<ByteArray> {
    override val descriptor: SerialDescriptor = PrimitiveSerialDescriptor("Base64UrlBytes", PrimitiveKind.STRING)

    override fun serialize(encoder: Encoder, value: ByteArray) {
        val text = Base64.getUrlEncoder().withoutPadding().encodeToString(value)
        encoder.encodeString(text)
    }

    override fun deserialize(decoder: Decoder): ByteArray {
        val text = decoder.decodeString()

        return decodeBase64Url(text)
    }
}

// The text may be a PRF output, so the message carries its length rather than the text itself.
private fun decodeBase64Url(text: String): ByteArray {
    return try {
        Base64.getUrlDecoder().decode(text)
    } catch (error: IllegalArgumentException) {
        val message = "Expected a base64url string, got ${text.length} characters that are not one"
        throw SerializationException(message, error)
    }
}
