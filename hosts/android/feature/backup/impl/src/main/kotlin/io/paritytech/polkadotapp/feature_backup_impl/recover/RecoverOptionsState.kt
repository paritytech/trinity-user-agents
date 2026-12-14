package io.paritytech.polkadotapp.feature_backup_impl.recover

import io.paritytech.polkadotapp.feature_backup_impl.domain.ScreenLockNotSetError
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError

sealed interface RecoverOptionsState {
    data class Options(val isPasskeyRestoreAvailable: Boolean) : RecoverOptionsState

    data object Restoring : RecoverOptionsState

    data class Failed(val reason: RestoreFailure) : RecoverOptionsState
}

enum class RestoreFailure { PASSKEY_NOT_FOUND, NO_SCREEN_LOCK, TRANSIENT, UNAVAILABLE }

// Anything that isn't a known passkey outcome, a failed accounts write included, is worth a retry.
internal fun Throwable.toRestoreFailure(): RestoreFailure = when (this) {
    PasskeyError.NotFound -> RestoreFailure.PASSKEY_NOT_FOUND
    ScreenLockNotSetError -> RestoreFailure.NO_SCREEN_LOCK
    is PasskeyError.Unavailable -> RestoreFailure.UNAVAILABLE
    else -> RestoreFailure.TRANSIENT
}
