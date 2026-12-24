package io.paritytech.polkadotapp.feature_backup_impl.domain

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_backup_impl.data.WalletBackupStore
import io.paritytech.polkadotapp.test_shared.FakeTimeProvider
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.time.Instant

private const val NOW_MILLIS = 1_795_694_400_000L

class RecordPasskeyPresenceUseCaseTest {
    private val walletBackupStore = mockk<WalletBackupStore>()
    private val recordPasskeyPresence = RecordPasskeyPresenceUseCase(
        walletBackupStore = walletBackupStore,
        timeProvider = FakeTimeProvider { NOW_MILLIS },
    )

    @Test
    fun `records whether the passkey exists as checked now`() = runTest {
        coEvery { walletBackupStore.recordPasskeyCheck(any()) } returns Result.success(Unit)

        val result = recordPasskeyPresence(exists = false)

        assertTrue("Expected success, got $result", result.isSuccess)
        val check = PasskeyCheck(exists = false, checkedAt = Instant.fromEpochMilliseconds(NOW_MILLIS))
        coVerify(exactly = 1) { walletBackupStore.recordPasskeyCheck(check) }
    }
}
