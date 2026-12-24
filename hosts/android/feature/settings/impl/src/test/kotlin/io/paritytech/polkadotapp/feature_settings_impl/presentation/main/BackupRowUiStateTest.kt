package io.paritytech.polkadotapp.feature_settings_impl.presentation.main

import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatus
import org.junit.Assert.assertEquals
import org.junit.Test
import kotlin.time.Instant

class BackupRowUiStateTest {
    @Test
    fun `a found passkey shows the passkey backup as ok`() {
        val row = WalletBackupStatus.BackedUpWithPasskey(Instant.fromEpochMilliseconds(0)).toBackupRowUiState()

        assertEquals(BackupRowUiState.BACKED_UP_WITH_PASSKEY, row)
        assertEquals(BackupRowTone.OK, row.tone)
    }

    @Test
    fun `a missing passkey shows a warning`() {
        val row = WalletBackupStatus.PasskeyMissing.toBackupRowUiState()

        assertEquals(BackupRowUiState.PASSKEY_NOT_FOUND, row)
        assertEquals(BackupRowTone.WARNING, row.tone)
    }

    @Test
    fun `a confirmed phrase shows the phrase backup as ok`() {
        val row = WalletBackupStatus.BackedUpWithPhrase.toBackupRowUiState()

        assertEquals(BackupRowUiState.BACKED_UP_WITH_PHRASE, row)
        assertEquals(BackupRowTone.OK, row.tone)
    }

    @Test
    fun `an imported phrase shows a neutral row`() {
        val row = WalletBackupStatus.ImportedPhrase.toBackupRowUiState()

        assertEquals(BackupRowUiState.IMPORTED_PHRASE, row)
        assertEquals(BackupRowTone.NEUTRAL, row.tone)
    }
}
