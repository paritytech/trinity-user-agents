package io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.utils.ActivityResultLostException
import io.paritytech.polkadotapp.feature_backup_impl.BackupRouter
import io.paritytech.polkadotapp.feature_backup_impl.domain.ScreenLockNotSetError
import io.paritytech.polkadotapp.feature_backup_impl.domain.createWallet.CreateWalletInteractor
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.PasskeyRetryAction
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.model.CreateWalletUiState
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.model.PasskeyFailedAction
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.model.PasskeyFailureReason
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test

class CreateWalletViewModelTest {
    private val tryAgain = PasskeyFailedAction.Retry(PasskeyRetryAction.TRY_AGAIN)
    private val setScreenLock = PasskeyFailedAction.Retry(PasskeyRetryAction.SET_SCREEN_LOCK)
    private val openChrome = PasskeyFailedAction.OpenChrome
    private val mainDispatcher = StandardTestDispatcher()
    private val router = mockk<BackupRouter>(relaxed = true)
    private val interactor = mockk<CreateWalletInteractor>()

    @Before
    fun setUp() {
        Dispatchers.setMain(mainDispatcher)
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    @Test
    fun `a double tap on Create passkey creates the wallet once`() = runTest(mainDispatcher) {
        withScreenLock(isSet = true)
        withPasskeyWalletResult(Result.success(Unit))
        val viewModel = CreateWalletViewModel(interactor, router)

        viewModel.onCreatePasskey()
        viewModel.onCreatePasskey()
        advanceUntilIdle()

        coVerify(exactly = 1) { interactor.createPasskeyWallet() }
    }

    @Test
    fun `a created passkey wallet finishes with CREATED`() = runTest(mainDispatcher) {
        withScreenLock(isSet = true)
        withPasskeyWalletResult(Result.success(Unit))
        val viewModel = CreateWalletViewModel(interactor, router)

        viewModel.onCreatePasskey()
        advanceUntilIdle()

        verifyFinishedWithCreated()
    }

    @Test
    fun `no screen lock stops before the passkey sheet and offers its settings`() = runTest(mainDispatcher) {
        withScreenLock(isSet = false)
        val viewModel = CreateWalletViewModel(interactor, router)

        viewModel.onCreatePasskey()
        advanceUntilIdle()
        viewModel.onRetry(PasskeyRetryAction.SET_SCREEN_LOCK)

        assertEquals(setScreenLock, mainActionOf(viewModel))
        verify { router.openScreenLockSettings() }
    }

    @Test
    fun `resuming with a screen lock now set starts creation`() = runTest(mainDispatcher) {
        withScreenLock(isSet = false)
        val viewModel = CreateWalletViewModel(interactor, router)
        viewModel.onCreatePasskey()
        advanceUntilIdle()

        withScreenLock(isSet = true)
        withPasskeyWalletResult(Result.success(Unit))
        viewModel.onScreenResumed()
        advanceUntilIdle()

        coVerify(exactly = 2) { interactor.createPasskeyWallet() }
        verifyFinishedWithCreated()
    }

    @Test
    fun `resuming still without a screen lock does nothing`() = runTest(mainDispatcher) {
        withScreenLock(isSet = false)
        val viewModel = CreateWalletViewModel(interactor, router)
        viewModel.onCreatePasskey()
        advanceUntilIdle()

        viewModel.onScreenResumed()
        advanceUntilIdle()

        assertEquals(setScreenLock, mainActionOf(viewModel))
        coVerify(exactly = 1) { interactor.createPasskeyWallet() }
    }

    @Test
    fun `a locked Password Manager offers to open Chrome`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(passwordManagerLocked())

        val failed = viewModel.state.value as? CreateWalletUiState.PasskeyFailed
        assertEquals(PasskeyFailureReason.PASSWORD_MANAGER_LOCKED, failed?.reason)
        assertEquals(openChrome, failed?.mainAction)
    }

    @Test
    fun `Open Chrome opens Chrome and keeps the failure`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(passwordManagerLocked())

        viewModel.onOpenChrome()

        verify { router.openChrome() }
        assertEquals(openChrome, mainActionOf(viewModel))
    }

    @Test
    fun `resuming after Chrome starts creation again`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(passwordManagerLocked())
        viewModel.onOpenChrome()

        withPasskeyWalletResult(Result.success(Unit))
        viewModel.onScreenResumed()
        advanceUntilIdle()

        coVerify(exactly = 2) { interactor.createPasskeyWallet() }
        verifyFinishedWithCreated()
    }

    @Test
    fun `resuming without a trip to Chrome does nothing`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(passwordManagerLocked())

        viewModel.onScreenResumed()
        advanceUntilIdle()

        coVerify(exactly = 1) { interactor.createPasskeyWallet() }
    }

    @Test
    fun `a cancelled passkey sheet offers Try again`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(PasskeyError.Cancelled)

        assertEquals(tryAgain, mainActionOf(viewModel))
    }

    @Test
    fun `a passkey sheet lost to a recreated activity is transient and offers Try again`() = runTest(mainDispatcher) {
        val lostResult = ActivityResultLostException("activity destroyed")
        val viewModel = failedViewModel(PasskeyError.Transient(lostResult))

        val failed = viewModel.state.value as? CreateWalletUiState.PasskeyFailed
        assertEquals(PasskeyFailureReason.TRANSIENT, failed?.reason)
        assertEquals(tryAgain, failed?.mainAction)
    }

    @Test
    fun `unavailable passkeys offer only Continue with a recovery phrase`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(PasskeyError.Unavailable(null))

        assertEquals(PasskeyFailedAction.ContinueWithPhrase, mainActionOf(viewModel))
    }

    @Test
    fun `Try again after a failure creates the wallet again`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(PasskeyError.Cancelled)

        viewModel.onRetry(PasskeyRetryAction.TRY_AGAIN)
        advanceUntilIdle()

        coVerify(exactly = 2) { interactor.createPasskeyWallet() }
    }

    @Test
    fun `Try again is ignored when the passkeys are unavailable`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(PasskeyError.Unavailable(null))

        viewModel.onRetry(PasskeyRetryAction.TRY_AGAIN)
        advanceUntilIdle()

        coVerify(exactly = 1) { interactor.createPasskeyWallet() }
    }

    @Test
    fun `Continue with a recovery phrase opens Write down phrase and keeps the failure`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(PasskeyError.Cancelled)

        viewModel.onUsePhrase()
        advanceUntilIdle()

        verify { router.openWriteDownPhrase() }
        assertEquals(tryAgain, mainActionOf(viewModel))
    }

    @Test
    fun `the intro offers the recovery phrase before any passkey attempt`() = runTest(mainDispatcher) {
        val viewModel = CreateWalletViewModel(interactor, router)

        viewModel.onUsePhrase()

        verify { router.openWriteDownPhrase() }
        coVerify(exactly = 0) { interactor.createPasskeyWallet() }
    }

    @Test
    fun `the recovery phrase is ignored while the passkey is being created`() = runTest(mainDispatcher) {
        withScreenLock(isSet = true)
        val pendingCreation = CompletableDeferred<Result<Unit>>()
        coEvery { interactor.createPasskeyWallet() } coAnswers { pendingCreation.await() }
        val viewModel = CreateWalletViewModel(interactor, router)
        viewModel.onCreatePasskey()
        advanceUntilIdle()

        viewModel.onUsePhrase()
        pendingCreation.complete(Result.success(Unit))
        advanceUntilIdle()

        verify(exactly = 0) { router.openWriteDownPhrase() }
    }

    @Test
    fun `back closes the screen with no result`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(PasskeyError.Cancelled)

        viewModel.onBackClick()

        verify { router.back() }
        verify(exactly = 0) { router.returnCreatedWallet() }
    }

    @Test
    fun `back is ignored while the passkey is being created`() = runTest(mainDispatcher) {
        withScreenLock(isSet = true)
        val pendingCreation = CompletableDeferred<Result<Unit>>()
        coEvery { interactor.createPasskeyWallet() } coAnswers { pendingCreation.await() }
        val viewModel = CreateWalletViewModel(interactor, router)
        viewModel.onCreatePasskey()
        advanceUntilIdle()

        viewModel.onBackClick()
        pendingCreation.complete(Result.success(Unit))
        advanceUntilIdle()

        verify(exactly = 0) { router.back() }
    }

    private fun TestScope.failedViewModel(error: Throwable): CreateWalletViewModel {
        withScreenLock(isSet = true)
        withPasskeyWalletResult(Result.failure(error))
        val viewModel = CreateWalletViewModel(interactor, router)
        viewModel.onCreatePasskey()
        advanceUntilIdle()
        return viewModel
    }

    private fun passwordManagerLocked(): PasskeyError {
        return PasskeyError.PasswordManagerLocked(IllegalStateException("[11000] Passphrase required."))
    }

    private fun withScreenLock(isSet: Boolean) {
        every { interactor.isScreenLockSet() } returns isSet
        if (!isSet) withPasskeyWalletResult(Result.failure(ScreenLockNotSetError))
    }

    private fun withPasskeyWalletResult(result: Result<Unit>) {
        coEvery { interactor.createPasskeyWallet() } returns result
    }

    private fun mainActionOf(viewModel: CreateWalletViewModel): PasskeyFailedAction? {
        val failed = viewModel.state.value as? CreateWalletUiState.PasskeyFailed
        return failed?.mainAction
    }

    private fun verifyFinishedWithCreated() {
        verify { router.returnCreatedWallet() }
    }
}
