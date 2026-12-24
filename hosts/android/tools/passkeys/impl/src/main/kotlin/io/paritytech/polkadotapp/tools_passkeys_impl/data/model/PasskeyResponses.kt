package io.paritytech.polkadotapp.tools_passkeys_impl.data.model

import kotlinx.serialization.Serializable

@Serializable
class PasskeyRegistrationResponse(
    val id: String,
    val response: PasskeyAttestationResponse,
    val authenticatorAttachment: PasskeyAuthenticatorAttachment?,
    val clientExtensionResults: PasskeyExtensionOutputs,
)

@Serializable
class PasskeyAttestationResponse(
    val authenticatorData: Base64UrlBytes?,
    val attestationObject: Base64UrlBytes?,
)

@Serializable
class PasskeyAuthenticationResponse(
    val id: String,
    val clientExtensionResults: PasskeyExtensionOutputs,
)

@Serializable
class PasskeyExtensionOutputs(val prf: PasskeyPrfOutputs?)

@Serializable
class PasskeyPrfOutputs(val results: PasskeyPrfValues?)
