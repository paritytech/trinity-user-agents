package io.paritytech.polkadotapp.tools_passkeys_impl.domain

import android.os.Build
import androidx.annotation.RequiresApi
import androidx.credentials.PrepareGetCredentialResponse
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialProviderConfigurationException
import androidx.credentials.exceptions.GetCredentialUnsupportedException
import androidx.credentials.exceptions.NoCredentialException
import com.google.android.gms.fido.fido2.api.common.ErrorCode
import io.paritytech.polkadotapp.common.utils.ActivityResultLostException
import io.paritytech.polkadotapp.common.utils.NoAttachedActivityException
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError
import io.paritytech.polkadotapp.tools_passkeys_impl.data.Fido2AuthenticatorException
import io.paritytech.polkadotapp.tools_passkeys_impl.data.Fido2RegistrationCancelledException
import io.paritytech.polkadotapp.tools_passkeys_impl.data.MalformedPasskeyResponseException

internal fun credentialManagerError(error: Throwable): PasskeyError {
    return when (error) {
        is MalformedPasskeyResponseException -> PasskeyError.Unavailable(error)
        is NoCredentialException -> PasskeyError.NotFound
        is GetCredentialCancellationException -> PasskeyError.Cancelled
        is GetCredentialUnsupportedException,
        is GetCredentialProviderConfigurationException -> PasskeyError.Unavailable(error)
        else -> PasskeyError.Transient(error)
    }
}

// Anything else failed before the sheet showed (pending intent, options) or in reading its result.
internal fun fido2RegistrationError(error: Throwable): PasskeyError {
    return when (error) {
        is Fido2AuthenticatorException -> fido2AuthenticatorError(error)
        is Fido2RegistrationCancelledException -> PasskeyError.Cancelled
        is ActivityResultLostException,
        is NoAttachedActivityException -> PasskeyError.Transient(error)
        else -> PasskeyError.Unavailable(error)
    }
}

private fun fido2AuthenticatorError(error: Fido2AuthenticatorException): PasskeyError {
    if (error.isPassphraseRequired()) return PasskeyError.PasswordManagerLocked(error)

    return when (error.errorCode) {
        ErrorCode.NOT_ALLOWED_ERR -> PasskeyError.Cancelled
        // DATA_ERR includes an RP ID that fails the assetlinks.json check, which retrying never fixes.
        ErrorCode.NOT_SUPPORTED_ERR,
        ErrorCode.SECURITY_ERR,
        ErrorCode.DATA_ERR -> PasskeyError.Unavailable(error)
        else -> PasskeyError.Transient(error)
    }
}

// Play Services gets status 11000 with an unlock PendingIntent when a Chrome sync passphrase locks
// Password Manager, but the FIDO2 sheet passes on only UNKNOWN_ERR and this message.
private const val PASSPHRASE_REQUIRED_STATUS = "[11000]"

private fun Fido2AuthenticatorException.isPassphraseRequired(): Boolean {
    val message = errorMessage ?: return false

    return errorCode == ErrorCode.UNKNOWN_ERR && message.startsWith(PASSPHRASE_REQUIRED_STATUS)
}

internal fun absentWhenNotFound(error: Throwable): Result<Boolean> {
    if (error is PasskeyError.NotFound) return Result.success(false)

    return Result.failure(error)
}

@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
internal fun preparedPasskeyExists(response: PrepareGetCredentialResponse, id: PasskeyId): Result<Boolean> {
    val hasPasskey = response.hasCredentialResults(PublicKeyCredential.TYPE_PUBLIC_KEY_CREDENTIAL)
    if (hasPasskey) return Result.success(true)
    if (!response.hasAuthenticationResults()) return Result.success(false)

    val cause = IllegalStateException("Passkey provider is locked; presence of ${id.base64Url} is unknown")
    return Result.failure(PasskeyError.Transient(cause))
}
