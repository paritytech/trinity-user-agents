package io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.formatters.time.TimeFormatter
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.loading.dataOrNull
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.common.utils.withLoading
import io.paritytech.polkadotapp.feature_backup_api.domain.ExistingPasskeyVerificationMethod
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatus
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.BackupProgress
import io.paritytech.polkadotapp.feature_settings_impl.SettingsRouter
import io.paritytech.polkadotapp.feature_settings_impl.domain.interactors.BackupStatusInteractor
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.error.PasskeyCheckFailedPresentationError
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.BackupStatusUiState
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.PasskeyCheckUiState
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.RestoredBalanceUiState
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.toBackupStatusKind
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import javax.inject.Inject
import io.paritytech.polkadotapp.common.R as RCommon

@HiltViewModel
class BackupStatusViewModel @Inject constructor(
    private val router: SettingsRouter,
    private val interactor: BackupStatusInteractor,
    private val timeFormatter: TimeFormatter,
) : BaseViewModel() {
    private val isCheckingPasskey = MutableStateFlow(false)

    private val canCheckPasskeyOnRequest = flowOf {
        interactor.passkeyVerificationMethod() == ExistingPasskeyVerificationMethod.ConfirmationRequired
    }

    val state: StateFlow<LoadingState<BackupStatusUiState>> = combine(
        interactor.observeStatus(),
        canCheckPasskeyOnRequest,
        isCheckingPasskey,
        interactor.observeBackupProgress(),
    ) { status, canCheckPasskey, isChecking, progress ->
        status.map { loadedStatus -> toUiState(loadedStatus, canCheckPasskey, isChecking, progress) }
    }
        .withLoading("BackupStatus")
        .stateIn(this, SharingStarted.Eagerly, LoadingState.Loading)

    fun back() {
        router.back()
    }

    fun onShowMnemonic() = launchUnit {
        interactor.performOneTimeAuthentication()
            .onAuthenticated { router.openMnemonic() }
    }

    fun onCheckPasskey() {
        val passkeyCheck = state.value.dataOrNull?.passkeyCheck
        if (passkeyCheck !is PasskeyCheckUiState.Available) return
        if (!isCheckingPasskey.compareAndSet(expect = false, update = true)) return

        launchUnit { checkPasskeyOnRequest() }
    }

    fun onRestoredBalanceUpdateClick() {
        interactor.startDeepSearch()
    }

    fun onRestoredBalanceCloseConfirm() {
        interactor.markBackupCompleted()
        showMessage(RCommon.string.settings_backup_restored_balance_completed)
    }

    private suspend fun checkPasskeyOnRequest() {
        interactor.checkPasskeyOnRequest()
            .onSuccess { exists -> if (exists) showMessage(RCommon.string.settings_backup_passkey_check_found) }
            .onFailure { showPresentationError(PasskeyCheckFailedPresentationError(it)) }

        isCheckingPasskey.value = false
    }

    private fun toUiState(
        status: WalletBackupStatus,
        canCheckPasskey: Boolean,
        isChecking: Boolean,
        progress: BackupProgress,
    ): BackupStatusUiState {
        val passkeyCheck = when {
            !canCheckPasskey || !status.isPasskeyCheckable() -> PasskeyCheckUiState.Hidden
            isChecking -> PasskeyCheckUiState.Checking
            else -> PasskeyCheckUiState.Available(lastCheckedText(status))
        }

        val statusKind = status.toBackupStatusKind()
        val restoredBalance = if (progress.isRestoredBalancePending()) RestoredBalanceUiState(progress.isInProgress()) else null
        return BackupStatusUiState(statusKind, passkeyCheck, restoredBalance)
    }

    private fun lastCheckedText(status: WalletBackupStatus): String? {
        val lastFoundAt = (status as? WalletBackupStatus.BackedUpWithPasskey)?.lastFoundAt ?: return null

        return timeFormatter.formatDate(lastFoundAt.toEpochMilliseconds())
    }

    private fun WalletBackupStatus.isPasskeyCheckable(): Boolean {
        return this is WalletBackupStatus.BackedUpWithPasskey || this is WalletBackupStatus.PasskeyMissing
    }
}
