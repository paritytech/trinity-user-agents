package io.paritytech.polkadotapp.feature_backup_impl.domain

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.coVerifyOrder
import io.mockk.just
import io.mockk.mockk
import io.mockk.runs
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_backup_impl.data.WalletBackupStore
import io.paritytech.polkadotapp.test_shared.FakeTimeProvider
import io.paritytech.polkadotapp.tools_backup_api.domain.PasskeyWallet
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.time.Instant

private const val NOW_MILLIS = 1_795_694_400_000L

class InitWalletUseCaseTest {
    private val entropy = ByteArray(16) { 7 }
    private val passkeyId = PasskeyId("passkey-id")

    private val accountRepository = mockk<AccountRepository>()
    private val walletBackupStore = mockk<WalletBackupStore>()
    private val initWallet = InitWalletUseCase(
        accountRepository = accountRepository,
        walletBackupStore = walletBackupStore,
        timeProvider = FakeTimeProvider { NOW_MILLIS },
    )

    @Test
    fun `an existing wallet is kept and no record or accounts are written`() = runTest {
        withExistingWallet(exists = true)

        val result = initWallet(NewWallet.FromPasskey(PasskeyWallet(passkeyId, entropy)))

        assertTrue("Expected a failure, got $result", result.exceptionOrNull() is WalletAlreadyExistsException)
        coVerify(exactly = 0) { walletBackupStore.save(any()) }
        coVerify(exactly = 0) { accountRepository.initAccounts(any()) }
    }

    @Test
    fun `a passkey wallet records the passkey as found now and unconfirmed before writing the accounts`() = runTest {
        withSavedRecord()
        withAccountsWritten()

        val result = initWallet(NewWallet.FromPasskey(PasskeyWallet(passkeyId, entropy)))

        assertSuccess(result)
        val expected = WalletBackup.Passkey(
            id = passkeyId,
            lastCheck = PasskeyCheck(exists = true, checkedAt = Instant.fromEpochMilliseconds(NOW_MILLIS)),
            isPhraseConfirmed = false,
        )
        verifyRecordSavedBeforeAccounts(expected)
    }

    @Test
    fun `a generated phrase wallet records a generated phrase before writing the accounts`() = runTest {
        withSavedRecord()
        withAccountsWritten()

        val result = initWallet(NewWallet.FromGeneratedPhrase(entropy))

        assertSuccess(result)
        verifyRecordSavedBeforeAccounts(WalletBackup.GeneratedPhrase)
    }

    @Test
    fun `an imported phrase wallet records an imported phrase before writing the accounts`() = runTest {
        withSavedRecord()
        withAccountsWritten()

        val result = initWallet(NewWallet.FromImportedPhrase(entropy))

        assertSuccess(result)
        verifyRecordSavedBeforeAccounts(WalletBackup.ImportedPhrase)
    }

    @Test
    fun `a failed record save writes no accounts`() = runTest {
        withExistingWallet(exists = false)
        coEvery { walletBackupStore.save(any()) } returns Result.failure(IllegalStateException("disk full"))

        val result = initWallet(NewWallet.FromGeneratedPhrase(entropy))

        assertTrue("Expected a failure, got $result", result.isFailure)
        coVerify(exactly = 0) { accountRepository.initAccounts(any()) }
    }

    @Test
    fun `a failed accounts write fails`() = runTest {
        withSavedRecord()
        coEvery { accountRepository.initAccounts(any()) } throws IllegalStateException("database locked")

        val result = initWallet(NewWallet.FromGeneratedPhrase(entropy))

        assertTrue("Expected a failure, got $result", result.isFailure)
    }

    private fun withExistingWallet(exists: Boolean) {
        coEvery { accountRepository.areAccountsInitialized() } returns exists
    }

    private fun withSavedRecord() {
        withExistingWallet(exists = false)
        coEvery { walletBackupStore.save(any()) } returns Result.success(Unit)
    }

    private fun withAccountsWritten() {
        coEvery { accountRepository.initAccounts(any()) } just runs
    }

    private fun verifyRecordSavedBeforeAccounts(record: WalletBackup) {
        coVerifyOrder {
            walletBackupStore.save(record)
            accountRepository.initAccounts(entropy)
        }
    }

    private fun assertSuccess(result: Result<Unit>) {
        assertTrue("Expected success, got ${result.exceptionOrNull()}", result.isSuccess)
    }
}
