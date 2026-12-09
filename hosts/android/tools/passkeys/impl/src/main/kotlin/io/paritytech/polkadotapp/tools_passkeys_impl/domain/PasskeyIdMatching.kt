package io.paritytech.polkadotapp.tools_passkeys_impl.domain

import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import java.util.Base64

// The FIDO2 API and Credential Manager may differ in base64url padding, so ids are compared as bytes.
internal fun PasskeyId.isCredential(credentialId: String): Boolean {
    val expected = decodeCredentialId(base64Url) ?: return false
    val actual = decodeCredentialId(credentialId) ?: return false

    return expected.contentEquals(actual)
}

private fun decodeCredentialId(id: String): ByteArray? {
    return runCatching { Base64.getUrlDecoder().decode(id) }.getOrNull()
}
