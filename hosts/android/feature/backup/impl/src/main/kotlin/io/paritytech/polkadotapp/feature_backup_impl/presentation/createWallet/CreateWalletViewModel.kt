package io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_backup_impl.BackupRouter
import io.paritytech.polkadotapp.feature_backup_impl.domain.createWallet.CreateWalletInteractor
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.PasskeyRetryAction
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.ensureIdleStateOnce
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.ensureState
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.CreateWalletState.CanCreatePasskey
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.CreateWalletState.CanUsePhrase
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.CreateWalletState.CreatingPasskey
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.CreateWalletState.Finishing
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.CreateWalletState.Intro
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.CreateWalletState.PasskeyFailed
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.model.CreateWalletUiState
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import javax.inject.Inject

@HiltViewModel
class CreateWalletViewModel @Inject constructor(
    private val interactor: CreateWalletInteractor,
    private val router: BackupRouter,
) : BaseViewModel() {
    private val walletState = MutableStateFlow<CreateWalletState>(Intro)

    val state: StateFlow<CreateWalletUiState> = walletState
        .map { it.toUiState() }
        .stateIn(this, SharingStarted.Eagerly, walletState.value.toUiState())

    fun onCreatePasskey() = walletState.ensureIdleStateOnce<_, CanCreatePasskey>(loading = CreatingPasskey) {
        createPasskeyWallet()
    }

    fun onRetry(action: PasskeyRetryAction) = when (action) {
        PasskeyRetryAction.TRY_AGAIN -> onCreatePasskey()
        PasskeyRetryAction.SET_SCREEN_LOCK -> onOpenScreenLockSettings()
    }

    fun onOpenChrome() = walletState.ensureState<_, PasskeyFailed.PasswordManagerLocked> {
        walletState.value = PasskeyFailed.PasswordManagerLocked(isUnlockingInChrome = true)
        router.openChrome()
    }

    fun onScreenResumed() {
        if (shouldRetryOnResume(walletState.value)) onCreatePasskey()
    }

    // The failure stays, so Back from the phrase screen shows it again.
    fun onUsePhrase() = walletState.ensureState<_, CanUsePhrase> { router.openWriteDownPhrase() }

    fun onBackClick() {
        if (walletState.value.isBusy()) return

        router.back()
    }

    private fun onOpenScreenLockSettings() = walletState.ensureState<_, PasskeyFailed.NoScreenLock> {
        router.openScreenLockSettings()
    }

    private fun shouldRetryOnResume(state: CreateWalletState): Boolean = when (state) {
        PasskeyFailed.NoScreenLock -> interactor.isScreenLockSet()
        is PasskeyFailed.PasswordManagerLocked -> state.isUnlockingInChrome
        else -> false
    }

    private suspend fun createPasskeyWallet() {
        interactor.createPasskeyWallet()
            .logFailure("Creating the passkey wallet failed")
            .onSuccess { finish() }
            .onFailure { walletState.value = it.toPasskeyFailed() }
    }

    private fun finish() {
        walletState.value = Finishing
        router.returnCreatedWallet()
    }
}
