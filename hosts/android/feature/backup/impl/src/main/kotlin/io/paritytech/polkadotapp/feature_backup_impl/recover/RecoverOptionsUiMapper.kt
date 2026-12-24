package io.paritytech.polkadotapp.feature_backup_impl.recover

import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.PasskeyRetryAction
import io.paritytech.polkadotapp.feature_backup_impl.recover.model.RecoverOptionsUiState
import io.paritytech.polkadotapp.feature_backup_impl.recover.model.RestoreFailedAction

fun RecoverOptionsState.toUiState(): RecoverOptionsUiState = when (this) {
    is RecoverOptionsState.Options -> RecoverOptionsUiState.Options(isPasskeyRestoreAvailable)
    RecoverOptionsState.Restoring -> RecoverOptionsUiState.Restoring
    is RecoverOptionsState.Failed -> reason.toFailedUiState()
}

private fun RestoreFailure.toFailedUiState(): RecoverOptionsUiState.Failed {
    return RecoverOptionsUiState.Failed(reason = this, mainAction = mainAction(), secondaryAction = secondaryAction())
}

private fun RestoreFailure.mainAction(): RestoreFailedAction = when (this) {
    RestoreFailure.PASSKEY_NOT_FOUND -> RestoreFailedAction.Retry(PasskeyRetryAction.TRY_AGAIN)
    RestoreFailure.NO_SCREEN_LOCK -> RestoreFailedAction.Retry(PasskeyRetryAction.SET_SCREEN_LOCK)
    RestoreFailure.TRANSIENT -> RestoreFailedAction.Retry(PasskeyRetryAction.TRY_AGAIN)
    RestoreFailure.UNAVAILABLE -> RestoreFailedAction.ImportRecoveryPhrase
}

private fun RestoreFailure.secondaryAction(): RestoreFailedAction? = when (this) {
    RestoreFailure.PASSKEY_NOT_FOUND -> RestoreFailedAction.ImportRecoveryPhrase
    RestoreFailure.NO_SCREEN_LOCK -> RestoreFailedAction.Retry(PasskeyRetryAction.TRY_AGAIN)
    RestoreFailure.TRANSIENT, RestoreFailure.UNAVAILABLE -> null
}
