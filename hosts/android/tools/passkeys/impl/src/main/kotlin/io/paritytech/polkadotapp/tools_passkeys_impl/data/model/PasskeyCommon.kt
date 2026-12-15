package io.paritytech.polkadotapp.tools_passkeys_impl.data.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import java.security.SecureRandom
import kotlin.time.Duration.Companion.seconds

private const val CHALLENGE_SIZE = 32

internal val PASSKEY_REQUEST_TIMEOUT = 60.seconds

private val passkeyRandom = SecureRandom()

@Serializable
enum class PasskeyCredentialType {
    @SerialName("public-key")
    PUBLIC_KEY,
}

@Serializable
enum class PasskeyAuthenticatorAttachment {
    @SerialName("platform")
    PLATFORM,

    @SerialName("cross-platform")
    CROSS_PLATFORM,
}

@Serializable
enum class PasskeyRequirement {
    @SerialName("required")
    REQUIRED,

    @SerialName("preferred")
    PREFERRED,
}

@Serializable
class PasskeyExtensionInputs(val prf: PasskeyPrfInputs) {
    companion object
}

@Serializable
class PasskeyPrfInputs(val eval: PasskeyPrfValues)

@Serializable
class PasskeyPrfValues(val first: Base64UrlBytes)

fun PasskeyExtensionInputs.Companion.prf(salt: ByteArray): PasskeyExtensionInputs {
    val eval = PasskeyPrfValues(first = salt)
    return PasskeyExtensionInputs(prf = PasskeyPrfInputs(eval))
}

// No server verifies the challenge, so a random one is enough.
internal fun randomChallenge(): ByteArray = randomPasskeyBytes(CHALLENGE_SIZE)

internal fun randomPasskeyBytes(size: Int): ByteArray = ByteArray(size).also(passkeyRandom::nextBytes)
