package io.paritytech.polkadotapp.tools_passkeys_impl

import io.novasama.substrate_sdk_android.extensions.fromHex
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyAttestationResponse
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyAuthenticationResponse
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyAuthenticatorAttachment
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyExtensionOutputs
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyPrfOutputs
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyPrfValues
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyRegistrationResponse
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable
import kotlinx.serialization.cbor.ByteString
import kotlinx.serialization.cbor.Cbor
import kotlinx.serialization.encodeToByteArray
import java.util.Base64

internal const val CREDENTIAL_ID = "Y3JlZGVudGlhbC1pZA"
internal val GPM_AAGUID = "ea9b8d664d011d213ce4b6b48cb575d4".fromHex()

internal const val FLAG_USER_PRESENT = 0x01
internal const val FLAG_USER_VERIFIED = 0x04
internal const val FLAG_BACKUP_ELIGIBLE = 0x08
internal const val FLAG_ATTESTED_CREDENTIAL = 0x40
internal const val SYNCED_PASSKEY_FLAGS = FLAG_USER_PRESENT or FLAG_USER_VERIFIED or FLAG_BACKUP_ELIGIBLE or FLAG_ATTESTED_CREDENTIAL

internal fun registrationResponse(
    response: PasskeyAttestationResponse,
    prfOutput: ByteArray?,
    attachment: PasskeyAuthenticatorAttachment?,
): PasskeyRegistrationResponse {
    return PasskeyRegistrationResponse(CREDENTIAL_ID, response, attachment, extensionOutputs(prfOutput))
}

internal fun authenticationResponse(id: String, prfOutput: ByteArray?): PasskeyAuthenticationResponse {
    return PasskeyAuthenticationResponse(id, extensionOutputs(prfOutput))
}

internal fun authenticatorDataResponse(aaguid: ByteArray, flags: Int = SYNCED_PASSKEY_FLAGS): PasskeyAttestationResponse {
    return PasskeyAttestationResponse(authenticatorData = authenticatorData(aaguid, flags), attestationObject = null)
}

@OptIn(ExperimentalSerializationApi::class)
internal fun attestationObjectResponse(aaguid: ByteArray, flags: Int = SYNCED_PASSKEY_FLAGS): PasskeyAttestationResponse {
    val authData = authenticatorData(aaguid, flags)
    val attestation = TestAttestationObject(fmt = "none", attStmt = emptyMap(), authData = authData)
    val attestationBytes = Cbor.encodeToByteArray(attestation)
    return PasskeyAttestationResponse(authenticatorData = null, attestationObject = attestationBytes)
}

internal fun base64Url(bytes: ByteArray): String = Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)

internal fun extensionOutputs(prfOutput: ByteArray?): PasskeyExtensionOutputs {
    val results = prfOutput?.let(::PasskeyPrfValues)
    return PasskeyExtensionOutputs(PasskeyPrfOutputs(results))
}

private fun authenticatorData(aaguid: ByteArray, flags: Int): ByteArray {
    val rpIdHash = ByteArray(32)
    val signCount = ByteArray(4)
    val credentialIdLength = ByteArray(2)
    return rpIdHash + flags.toByte() + signCount + aaguid + credentialIdLength
}

@OptIn(ExperimentalSerializationApi::class)
@Serializable
private class TestAttestationObject(
    val fmt: String,
    val attStmt: Map<String, String>,
    @ByteString val authData: ByteArray,
)
