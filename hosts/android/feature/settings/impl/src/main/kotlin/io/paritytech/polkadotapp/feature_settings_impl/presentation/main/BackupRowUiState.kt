package io.paritytech.polkadotapp.feature_settings_impl.presentation.main

import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatus

enum class BackupRowUiState(val tone: BackupRowTone) {
    BACKED_UP_WITH_PASSKEY(BackupRowTone.OK),
    PASSKEY_NOT_FOUND(BackupRowTone.WARNING),
    BACKED_UP_WITH_PHRASE(BackupRowTone.OK),
    IMPORTED_PHRASE(BackupRowTone.NEUTRAL),
    RESTORED_BALANCE_PENDING(BackupRowTone.WARNING),
}

enum class BackupRowTone {
    OK,
    WARNING,
    NEUTRAL,
}

fun WalletBackupStatus.toBackupRowUiState(): BackupRowUiState = when (this) {
    is WalletBackupStatus.BackedUpWithPasskey -> BackupRowUiState.BACKED_UP_WITH_PASSKEY
    WalletBackupStatus.PasskeyMissing -> BackupRowUiState.PASSKEY_NOT_FOUND
    WalletBackupStatus.BackedUpWithPhrase -> BackupRowUiState.BACKED_UP_WITH_PHRASE
    WalletBackupStatus.ImportedPhrase -> BackupRowUiState.IMPORTED_PHRASE
}
