package io.paritytech.polkadotapp.feature_backup_api.domain

import kotlinx.coroutines.flow.Flow

interface WalletBackupStatusService {
    /** Emits a failure while the stored backup record can't be read. */
    fun observeStatus(): Flow<Result<WalletBackupStatus>>

    /**
     * True for a passkey wallet whose phrase the user hasn't confirmed writing down, whether or not its passkey is found.
     *
     * Emits a failure while the stored backup record can't be read.
     */
    fun observeIsFirstTimePhraseConfirmationRelevant(): Flow<Result<Boolean>>

    /** Records that the user wrote the phrase down; does nothing unless the wallet came from a passkey. */
    suspend fun confirmPhraseWrittenDown(): Result<Unit>

    suspend fun passkeyVerificationMethod(): ExistingPasskeyVerificationMethod

    /**
     * Checks the wallet's passkey the way [passkeyVerificationMethod] says, records and returns whether it still exists.
     *
     * Fails with the passkey error when the check is cancelled or fails; that records nothing.
     */
    suspend fun checkPasskey(): Result<Boolean>
}

sealed interface ExistingPasskeyVerificationMethod {
    /** The wallet doesn't come from a passkey. */
    data object NotApplicable : ExistingPasskeyVerificationMethod

    /** Android 14 and newer: the passkey is checked without UI at every launch. */
    data object Silent : ExistingPasskeyVerificationMethod

    /** Android 13 and older: the user checks the passkey on request with [WalletBackupStatusService.checkPasskey]. */
    data object ConfirmationRequired : ExistingPasskeyVerificationMethod
}
