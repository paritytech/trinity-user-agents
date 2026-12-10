package io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet

import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.PasskeyRetryAction
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.CreateWalletState.CreatingPasskey
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.CreateWalletState.Finishing
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.CreateWalletState.Intro
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.CreateWalletState.PasskeyFailed
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.model.CreateWalletUiState
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.model.PasskeyFailedAction
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.model.PasskeyFailureReason

fun CreateWalletState.toUiState(): CreateWalletUiState = when (this) {
    Intro -> CreateWalletUiState.Intro
    CreatingPasskey, Finishing -> CreateWalletUiState.WaitingForPasskey
    is PasskeyFailed -> toFailedUiState()
}

private fun PasskeyFailed.toFailedUiState(): CreateWalletUiState.PasskeyFailed {
    return CreateWalletUiState.PasskeyFailed(reason = toReason(), mainAction = mainAction())
}

private fun PasskeyFailed.toReason(): PasskeyFailureReason = when (this) {
    PasskeyFailed.Cancelled -> PasskeyFailureReason.CANCELLED
    PasskeyFailed.Transient -> PasskeyFailureReason.TRANSIENT
    PasskeyFailed.NoScreenLock -> PasskeyFailureReason.NO_SCREEN_LOCK
    is PasskeyFailed.PasswordManagerLocked -> PasskeyFailureReason.PASSWORD_MANAGER_LOCKED
    PasskeyFailed.Unavailable -> PasskeyFailureReason.UNAVAILABLE
}

private fun PasskeyFailed.mainAction(): PasskeyFailedAction = when (this) {
    PasskeyFailed.Cancelled, PasskeyFailed.Transient -> PasskeyFailedAction.Retry(PasskeyRetryAction.TRY_AGAIN)
    PasskeyFailed.NoScreenLock -> PasskeyFailedAction.Retry(PasskeyRetryAction.SET_SCREEN_LOCK)
    is PasskeyFailed.PasswordManagerLocked -> PasskeyFailedAction.OpenChrome
    PasskeyFailed.Unavailable -> PasskeyFailedAction.ContinueWithPhrase
}
