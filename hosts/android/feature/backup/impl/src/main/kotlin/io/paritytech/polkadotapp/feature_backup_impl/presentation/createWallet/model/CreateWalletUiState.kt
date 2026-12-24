package io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.model

import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.PasskeyRetryAction

sealed interface CreateWalletUiState {
    data object Intro : CreateWalletUiState

    data object WaitingForPasskey : CreateWalletUiState

    data class PasskeyFailed(
        val reason: PasskeyFailureReason,
        val mainAction: PasskeyFailedAction,
    ) : CreateWalletUiState
}

enum class PasskeyFailureReason {
    CANCELLED,
    TRANSIENT,
    NO_SCREEN_LOCK,
    PASSWORD_MANAGER_LOCKED,
    UNAVAILABLE,
}

sealed interface PasskeyFailedAction {
    data class Retry(val action: PasskeyRetryAction) : PasskeyFailedAction

    data object OpenChrome : PasskeyFailedAction

    data object ContinueWithPhrase : PasskeyFailedAction
}
