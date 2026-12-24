package io.paritytech.polkadotapp.feature_backup_impl.domain

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.mockk
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.feature_backup_api.domain.ExistingPasskeyVerificationMethod
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatusService
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertTrue
import org.junit.Test

class PasskeyPresenceCheckTest {
    private val walletBackupStatusService = mockk<WalletBackupStatusService>()
    private val presenceCheck = PasskeyPresenceCheck(walletBackupStatusService)

    @Test
    fun `a passkey wallet that can be checked silently is checked at launch`() = runTest {
        withVerificationMethod(ExistingPasskeyVerificationMethod.Silent)
        coEvery { walletBackupStatusService.checkPasskey() } returns Result.success(true)

        runPresenceCheck()

        coVerify(exactly = 1) { walletBackupStatusService.checkPasskey() }
    }

    @Test
    fun `nothing is checked at launch when the check needs the user`() = runTest {
        withVerificationMethod(ExistingPasskeyVerificationMethod.ConfirmationRequired)

        runPresenceCheck()

        coVerify(exactly = 0) { walletBackupStatusService.checkPasskey() }
    }

    @Test
    fun `nothing is checked at launch for a wallet without a passkey`() = runTest {
        withVerificationMethod(ExistingPasskeyVerificationMethod.NotApplicable)

        runPresenceCheck()

        coVerify(exactly = 0) { walletBackupStatusService.checkPasskey() }
    }

    @Test
    fun `a failed launch check does not fail the app start`() = runTest {
        withVerificationMethod(ExistingPasskeyVerificationMethod.Silent)
        val locked = PasskeyError.Transient(IllegalStateException("provider locked"))
        coEvery { walletBackupStatusService.checkPasskey() } returns Result.failure(locked)

        val result = runPresenceCheck()

        assertTrue("Expected success, got $result", result.isSuccess)
    }

    private fun TestScope.runPresenceCheck(): Result<Unit> {
        val result = with(ComputationalScope(this)) { presenceCheck.initialize() }
        testScheduler.advanceUntilIdle()

        return result
    }

    private fun withVerificationMethod(method: ExistingPasskeyVerificationMethod) {
        coEvery { walletBackupStatusService.passkeyVerificationMethod() } returns method
    }
}
