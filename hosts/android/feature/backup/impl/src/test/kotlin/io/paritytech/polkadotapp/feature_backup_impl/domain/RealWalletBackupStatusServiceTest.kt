package io.paritytech.polkadotapp.feature_backup_impl.domain

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_backup_api.domain.ExistingPasskeyVerificationMethod
import io.paritytech.polkadotapp.feature_backup_impl.data.WalletBackupStore
import io.paritytech.polkadotapp.tools_backup_api.domain.WalletPasskeysService
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyExistenceCheck
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.time.Instant

class RealWalletBackupStatusServiceTest {
    private val passkeyId = PasskeyId("passkey-id")
    private val passkeyRecord = WalletBackup.Passkey(
        id = passkeyId,
        lastCheck = PasskeyCheck(exists = false, checkedAt = Instant.fromEpochMilliseconds(1_000L)),
        isPhraseConfirmed = false,
    )

    private val walletBackupStore = mockk<WalletBackupStore>()
    private val walletPasskeysService = mockk<WalletPasskeysService>()
    private val recordPasskeyPresence = mockk<RecordPasskeyPresenceUseCase>()
    private val statusService = RealWalletBackupStatusService(
        walletBackupStore = walletBackupStore,
        walletPasskeysService = walletPasskeysService,
        recordPasskeyPresence = recordPasskeyPresence,
    )

    @Test
    fun `an existing passkey is recorded as found`() = runTest {
        withRecord(passkeyRecord)
        withExistenceCheckResult(Result.success(true))

        val exists = statusService.checkPasskey().getOrThrow()

        assertTrue(exists)
        coVerify(exactly = 1) { recordPasskeyPresence(exists = true) }
    }

    @Test
    fun `a passkey that no longer exists is recorded as missing`() = runTest {
        withRecord(passkeyRecord)
        withExistenceCheckResult(Result.success(false))

        statusService.checkPasskey()

        coVerify(exactly = 1) { recordPasskeyPresence(exists = false) }
    }

    @Test
    fun `a cancelled check records nothing`() = runTest {
        withRecord(passkeyRecord)
        withExistenceCheckResult(Result.failure(PasskeyError.Cancelled))

        val error = statusService.checkPasskey().exceptionOrNull()

        assertSame(PasskeyError.Cancelled, error)
        verifyNothingRecorded()
    }

    @Test
    fun `a phrase wallet's passkey is never checked`() = runTest {
        withRecord(WalletBackup.GeneratedPhrase)

        val result = statusService.checkPasskey()

        assertTrue("Expected a failure, got $result", result.isFailure)
        coVerify(exactly = 0) { walletPasskeysService.checkPasskeyExists(any()) }
    }

    @Test
    fun `a passkey wallet is verified the way the device checks passkeys`() = runTest {
        withRecord(passkeyRecord)

        val methods = listOf(PasskeyExistenceCheck.SILENT, PasskeyExistenceCheck.CONFIRMATION_REQUIRED)
            .map { existenceCheck -> verificationMethodWith(existenceCheck) }

        val expected = listOf(ExistingPasskeyVerificationMethod.Silent, ExistingPasskeyVerificationMethod.ConfirmationRequired)
        assertEquals(expected, methods)
    }

    @Test
    fun `a phrase wallet has no passkey to verify`() = runTest {
        withRecord(WalletBackup.ImportedPhrase)

        val method = verificationMethodWith(PasskeyExistenceCheck.CONFIRMATION_REQUIRED)

        assertEquals(ExistingPasskeyVerificationMethod.NotApplicable, method)
    }

    @Test
    fun `an unreadable record has no passkey to verify`() = runTest {
        coEvery { walletBackupStore.read() } returns Result.failure(IllegalStateException("Unreadable"))

        val method = verificationMethodWith(PasskeyExistenceCheck.CONFIRMATION_REQUIRED)

        assertEquals(ExistingPasskeyVerificationMethod.NotApplicable, method)
    }

    @Test
    fun `the first phrase confirmation matters only for an unconfirmed passkey wallet, found or not`() = runTest {
        val records = listOf(
            passkeyRecord,
            passkeyRecord.copy(lastCheck = passkeyRecord.lastCheck.copy(exists = true)),
            passkeyRecord.copy(isPhraseConfirmed = true),
            WalletBackup.GeneratedPhrase,
            WalletBackup.ImportedPhrase,
        )

        val isRelevant = records.map { record -> isFirstTimePhraseConfirmationRelevant(record) }

        assertEquals(listOf(true, true, false, false, false), isRelevant)
    }

    @Test
    fun `an unreadable record is observed as a failure`() = runTest {
        val error = IllegalStateException("Unreadable")
        every { walletBackupStore.observe() } returns flowOf(Result.failure(error))

        val status = statusService.observeStatus().first()
        val isRelevant = statusService.observeIsFirstTimePhraseConfirmationRelevant().first()

        assertSame(error, status.exceptionOrNull())
        assertSame(error, isRelevant.exceptionOrNull())
    }

    private suspend fun verificationMethodWith(existenceCheck: PasskeyExistenceCheck): ExistingPasskeyVerificationMethod {
        every { walletPasskeysService.passkeyExistenceCheck() } returns existenceCheck

        return statusService.passkeyVerificationMethod()
    }

    private suspend fun isFirstTimePhraseConfirmationRelevant(record: WalletBackup): Boolean {
        withRecord(record)

        return statusService.observeIsFirstTimePhraseConfirmationRelevant().first().getOrThrow()
    }

    private fun withRecord(record: WalletBackup) {
        coEvery { walletBackupStore.read() } returns Result.success(record)
        every { walletBackupStore.observe() } returns flowOf(Result.success(record))
        coEvery { recordPasskeyPresence(any()) } returns Result.success(Unit)
    }

    private fun withExistenceCheckResult(result: Result<Boolean>) {
        coEvery { walletPasskeysService.checkPasskeyExists(passkeyId) } returns result
    }

    private fun verifyNothingRecorded() {
        coVerify(exactly = 0) { recordPasskeyPresence(any()) }
    }
}
