package io.paritytech.polkadotapp.feature_backup_impl.recover.model

import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.PasskeyRetryAction
import io.paritytech.polkadotapp.feature_backup_impl.recover.RestoreFailure

sealed interface RecoverOptionsUiState {
    data class Options(val isPasskeyRestoreAvailable: Boolean) : RecoverOptionsUiState

    data object Restoring : RecoverOptionsUiState

    data class Failed(
        val reason: RestoreFailure,
        val mainAction: RestoreFailedAction,
        val secondaryAction: RestoreFailedAction?,
    ) : RecoverOptionsUiState
}

sealed interface RestoreFailedAction {
    data class Retry(val action: PasskeyRetryAction) : RestoreFailedAction

    data object ImportRecoveryPhrase : RestoreFailedAction
}
