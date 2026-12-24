package io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet

import io.paritytech.polkadotapp.feature_backup_impl.domain.ScreenLockNotSetError
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError

sealed interface CreateWalletState {
    sealed interface CanCreatePasskey : CreateWalletState

    sealed interface CanUsePhrase : CreateWalletState

    data object Intro : CanCreatePasskey, CanUsePhrase

    data object CreatingPasskey : CreateWalletState

    sealed interface PasskeyFailed : CanUsePhrase {
        data object Cancelled : PasskeyFailed, CanCreatePasskey

        data object Transient : PasskeyFailed, CanCreatePasskey

        // Resuming with a lock set starts creation again, so this is a CanCreatePasskey too.
        data object NoScreenLock : PasskeyFailed, CanCreatePasskey

        // Only a return from Chrome retries: the FIDO2 sheet resumes the screen too, and a retry on that would loop.
        data class PasswordManagerLocked(val isUnlockingInChrome: Boolean) : PasskeyFailed, CanCreatePasskey

        data object Unavailable : PasskeyFailed
    }

    data object Finishing : CreateWalletState
}

internal fun CreateWalletState.isBusy(): Boolean {
    return this == CreateWalletState.CreatingPasskey || this == CreateWalletState.Finishing
}

// Anything that isn't a known passkey outcome, a failed accounts write included, is worth a retry.
internal fun Throwable.toPasskeyFailed(): CreateWalletState.PasskeyFailed = when (this) {
    PasskeyError.Cancelled -> CreateWalletState.PasskeyFailed.Cancelled
    ScreenLockNotSetError -> CreateWalletState.PasskeyFailed.NoScreenLock
    is PasskeyError.PasswordManagerLocked -> CreateWalletState.PasskeyFailed.PasswordManagerLocked(isUnlockingInChrome = false)
    is PasskeyError.Unavailable -> CreateWalletState.PasskeyFailed.Unavailable
    else -> CreateWalletState.PasskeyFailed.Transient
}
