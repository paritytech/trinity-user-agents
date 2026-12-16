package io.paritytech.polkadotapp.feature_backup_impl.recover.domain

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_backup_impl.domain.InitWalletUseCase
import io.paritytech.polkadotapp.feature_backup_impl.domain.NewWallet
import io.paritytech.polkadotapp.feature_backup_impl.domain.ScreenLockNotSetError
import io.paritytech.polkadotapp.tools_authentication_api.domain.DeviceLockStatus
import io.paritytech.polkadotapp.tools_backup_api.domain.PasskeyWallet
import io.paritytech.polkadotapp.tools_backup_api.domain.WalletPasskeysService
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RecoverOptionsInteractorTest {
    private val passkeyWallet = PasskeyWallet(PasskeyId("passkey-id"), ByteArray(16) { 5 })

    private val walletPasskeysService = mockk<WalletPasskeysService>()
    private val initWallet = mockk<InitWalletUseCase>()
    private val deviceLockStatus = mockk<DeviceLockStatus>()
    private val interactor = RecoverOptionsInteractor(walletPasskeysService, initWallet, deviceLockStatus)

    @Test
    fun `no screen lock fails before any passkey sheet`() = runTest {
        every { deviceLockStatus.isDeviceSecure() } returns false

        val result = interactor.restoreFromPasskey()

        assertEquals(ScreenLockNotSetError, result.exceptionOrNull())
        coVerify(exactly = 0) { walletPasskeysService.recoverWalletFromPasskey() }
    }

    @Test
    fun `a chosen passkey initialises the wallet from it`() = runTest {
        every { deviceLockStatus.isDeviceSecure() } returns true
        coEvery { walletPasskeysService.recoverWalletFromPasskey() } returns Result.success(passkeyWallet)
        coEvery { initWallet(any()) } returns Result.success(Unit)

        val result = interactor.restoreFromPasskey()

        assertTrue("Expected success, got ${result.exceptionOrNull()}", result.isSuccess)
        coVerify { initWallet(match { it is NewWallet.FromPasskey && it.wallet === passkeyWallet }) }
    }

    @Test
    fun `a failed passkey writes no wallet`() = runTest {
        every { deviceLockStatus.isDeviceSecure() } returns true
        coEvery { walletPasskeysService.recoverWalletFromPasskey() } returns Result.failure(PasskeyError.NotFound)

        val result = interactor.restoreFromPasskey()

        assertEquals(PasskeyError.NotFound, result.exceptionOrNull())
        coVerify(exactly = 0) { initWallet(any()) }
    }

    @Test
    fun `passkey restore availability follows the passkey service`() {
        every { walletPasskeysService.isAvailable() } returns false

        assertEquals(false, interactor.isPasskeyRestoreAvailable())
    }
}
