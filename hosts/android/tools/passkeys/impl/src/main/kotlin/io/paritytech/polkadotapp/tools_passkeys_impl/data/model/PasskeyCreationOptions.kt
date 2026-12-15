package io.paritytech.polkadotapp.tools_passkeys_impl.data.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

private const val USER_ID_SIZE = 16
private const val ES256 = -7
private const val RS256 = -257

@Serializable
class PasskeyCreationOptions(
    val rp: PasskeyRelyingParty,
    val user: PasskeyUser,
    val challenge: Base64UrlBytes,
    val pubKeyCredParams: List<PasskeyCredentialParameters>,
    val timeout: Long,
    val attestation: PasskeyAttestation,
    val authenticatorSelection: PasskeyAuthenticatorSelection,
    val extensions: PasskeyExtensionInputs,
) {
    companion object
}

@Serializable
class PasskeyRelyingParty(val id: String, val name: String)

@Serializable
class PasskeyUser(val id: Base64UrlBytes, val name: String, val displayName: String)

@Serializable
class PasskeyCredentialParameters(val type: PasskeyCredentialType, val alg: Int)

@Serializable
class PasskeyAuthenticatorSelection(
    val residentKey: PasskeyRequirement,
    val userVerification: PasskeyRequirement,
    val authenticatorAttachment: PasskeyAuthenticatorAttachment,
)

@Serializable
enum class PasskeyAttestation {
    @SerialName("none")
    NONE,
}

/** A discoverable, user-verified passkey on this phone for [userName], named [displayName], that evaluates PRF for [prfSalt] on creation. */
fun PasskeyCreationOptions.Companion.prfPasskey(
    rp: PasskeyRelyingParty,
    userName: String,
    displayName: String,
    prfSalt: ByteArray,
): PasskeyCreationOptions = PasskeyCreationOptions(
    rp = rp,
    user = PasskeyUser(id = randomPasskeyBytes(USER_ID_SIZE), name = userName, displayName = displayName),
    challenge = randomChallenge(),
    pubKeyCredParams = listOf(publicKeyAlgorithm(ES256), publicKeyAlgorithm(RS256)),
    timeout = PASSKEY_REQUEST_TIMEOUT.inWholeMilliseconds,
    attestation = PasskeyAttestation.NONE,
    authenticatorSelection = PasskeyAuthenticatorSelection(
        residentKey = PasskeyRequirement.REQUIRED,
        userVerification = PasskeyRequirement.REQUIRED,
        authenticatorAttachment = PasskeyAuthenticatorAttachment.PLATFORM,
    ),
    extensions = PasskeyExtensionInputs.prf(prfSalt),
)

private fun publicKeyAlgorithm(algorithm: Int): PasskeyCredentialParameters {
    return PasskeyCredentialParameters(PasskeyCredentialType.PUBLIC_KEY, algorithm)
}
