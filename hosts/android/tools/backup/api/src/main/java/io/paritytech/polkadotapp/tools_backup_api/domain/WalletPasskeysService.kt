package io.paritytech.polkadotapp.tools_backup_api.domain

import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyExistenceCheck
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError

/**
 * Derives the wallet from a Google Password Manager passkey: the PRF output for a fixed salt becomes
 * the BIP39 entropy, so the same passkey gives the same wallet on every device.
 *
 * Failures are [PasskeyError]s.
 */
interface WalletPasskeysService {
    /** False when no passkey domain is configured, which is always the case in vanilla builds. */
    fun isAvailable(): Boolean

    /** Shows the FIDO2 sheet; the new passkey lands in Google Password Manager, named with its creation date. */
    suspend fun createWalletPasskey(): Result<PasskeyWallet>

    /** Shows the Credential Manager sheet listing every Polkadot App passkey. */
    suspend fun recoverWalletFromPasskey(): Result<PasskeyWallet>

    /** Checks that the passkey [id] still exists, the way [passkeyExistenceCheck] says. */
    suspend fun checkPasskeyExists(id: PasskeyId): Result<Boolean>

    fun passkeyExistenceCheck(): PasskeyExistenceCheck
}

class PasskeyWallet(
    val passkeyId: PasskeyId,
    /** BIP39 entropy of a 12-word phrase. */
    val entropy: ByteArray,
)
