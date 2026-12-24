package io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models

import androidx.compose.runtime.Immutable
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatus

@Immutable
data class BackupStatusUiState(
    val status: BackupStatusKind,
    val passkeyCheck: PasskeyCheckUiState,
    val restoredBalance: RestoredBalanceUiState?,
)

data class RestoredBalanceUiState(val isInProgress: Boolean)

enum class BackupStatusKind {
    BACKED_UP_WITH_PASSKEY,
    BACKED_UP_WITH_PHRASE,
    PASSKEY_MISSING,
    IMPORTED_PHRASE,
}

sealed interface PasskeyCheckUiState {
    data object Hidden : PasskeyCheckUiState

    data class Available(val lastCheckedText: String?) : PasskeyCheckUiState

    data object Checking : PasskeyCheckUiState
}

fun WalletBackupStatus.toBackupStatusKind(): BackupStatusKind = when (this) {
    is WalletBackupStatus.BackedUpWithPasskey -> BackupStatusKind.BACKED_UP_WITH_PASSKEY
    WalletBackupStatus.BackedUpWithPhrase -> BackupStatusKind.BACKED_UP_WITH_PHRASE
    WalletBackupStatus.PasskeyMissing -> BackupStatusKind.PASSKEY_MISSING
    WalletBackupStatus.ImportedPhrase -> BackupStatusKind.IMPORTED_PHRASE
}
