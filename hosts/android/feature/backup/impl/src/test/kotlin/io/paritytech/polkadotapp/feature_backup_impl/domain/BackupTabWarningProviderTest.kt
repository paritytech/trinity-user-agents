package io.paritytech.polkadotapp.feature_backup_impl.domain

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatus
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatusService
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import kotlin.time.Instant

class BackupTabWarningProviderTest {
    private val statusService = mockk<WalletBackupStatusService>()
    private val warningProvider = BackupTabWarningProvider(statusService)

    @Test
    fun `only a missing passkey warns`() = runTest {
        val statuses = listOf(
            WalletBackupStatus.BackedUpWithPasskey(Instant.fromEpochMilliseconds(1_000L)),
            WalletBackupStatus.BackedUpWithPhrase,
            WalletBackupStatus.PasskeyMissing,
            WalletBackupStatus.ImportedPhrase,
        )

        val warnings = statuses.map { status -> warningFor(Result.success(status)) }

        assertEquals(listOf(false, false, true, false), warnings)
    }

    @Test
    fun `an unreadable status does not warn`() = runTest {
        val warning = warningFor(Result.failure(IllegalStateException("Unreadable")))

        assertFalse(warning)
    }

    private suspend fun warningFor(status: Result<WalletBackupStatus>): Boolean {
        every { statusService.observeStatus() } returns flowOf(status)

        return warningProvider.observeWarning().first()
    }
}
