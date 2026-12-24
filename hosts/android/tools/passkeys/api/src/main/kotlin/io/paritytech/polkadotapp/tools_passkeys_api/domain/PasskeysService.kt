package io.paritytech.polkadotapp.tools_passkeys_api.domain

import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError

/**
 * Google Password Manager passkeys of this app's relying party that evaluate the PRF extension.
 *
 * Failures are [PasskeyError]s.
 */
interface PasskeysService {
    /** False when no relying party is configured, which is always the case in vanilla builds. */
    fun isAvailable(): Boolean

    /**
     * Shows the FIDO2 sheet and returns the new passkey with its PRF output for [prfSalt].
     *
     * The passkey is saved for the account [userName] and shown as [displayName].
     */
    suspend fun registerPrfPasskey(userName: String, displayName: String, prfSalt: ByteArray): Result<PrfPasskey>

    /** Shows the Credential Manager sheet listing every passkey of this app and returns the picked one. */
    suspend fun getPrfPasskey(prfSalt: ByteArray): Result<PrfPasskey>

    /** Checks that the passkey [id] still exists, the way [prfPasskeyExistenceCheck] says. */
    suspend fun checkPrfPasskeyExists(id: PasskeyId): Result<Boolean>

    /** How [checkPrfPasskeyExists] runs on this device. */
    fun prfPasskeyExistenceCheck(): PasskeyExistenceCheck
}

enum class PasskeyExistenceCheck {
    /** Android 14 and newer: no UI. */
    SILENT,

    /** Android 13 and older: shows the Credential Manager sheet for the passkey, which the user confirms. */
    CONFIRMATION_REQUIRED,
}

class PrfPasskey(val id: PasskeyId, val prfOutput: ByteArray)

@JvmInline
value class PasskeyId(val base64Url: String)
