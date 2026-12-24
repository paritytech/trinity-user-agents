package io.paritytech.polkadotapp.feature_backup_impl.recover

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.feature_backup_api.presentation.RecoverOptionsPayload
import io.paritytech.polkadotapp.feature_backup_impl.BackupRouter
import io.paritytech.polkadotapp.feature_backup_impl.domain.ScreenLockNotSetError
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.PasskeyRetryAction
import io.paritytech.polkadotapp.feature_backup_impl.recover.domain.RecoverOptionsInteractor
import io.paritytech.polkadotapp.feature_backup_impl.recover.model.RecoverOptionsUiState
import io.paritytech.polkadotapp.feature_backup_impl.recover.model.RestoreFailedAction
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError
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
import java.io.IOException

class RecoverOptionsViewModelTest {
    private val tryAgain = RestoreFailedAction.Retry(PasskeyRetryAction.TRY_AGAIN)
    private val setScreenLock = RestoreFailedAction.Retry(PasskeyRetryAction.SET_SCREEN_LOCK)
    private val mainDispatcher = StandardTestDispatcher()
    private val router = mockk<BackupRouter>(relaxed = true)
    private val interactor = mockk<RecoverOptionsInteractor>()

    @Before
    fun setUp() {
        Dispatchers.setMain(mainDispatcher)
        every { interactor.isPasskeyRestoreAvailable() } returns true
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    @Test
    fun `Use passkey is hidden when passkey restore is unavailable`() = runTest(mainDispatcher) {
        every { interactor.isPasskeyRestoreAvailable() } returns false

        val viewModel = RecoverOptionsViewModel(router, interactor)

        assertEquals(RecoverOptionsUiState.Options(isPasskeyRestoreAvailable = false), viewModel.state.value)
    }

    @Test
    fun `a restored wallet closes the sheet with RESTORED`() = runTest(mainDispatcher) {
        withRestoreResult(Result.success(Unit))
        val viewModel = RecoverOptionsViewModel(router, interactor)

        viewModel.onRestoreFromPasskey()
        advanceUntilIdle()

        verify { router.backWithResult(RecoverOptionsPayload.REQUEST_KEY, RecoverOptionsPayload.Result.RESTORED) }
    }

    @Test
    fun `a double tap on Use passkey restores once`() = runTest(mainDispatcher) {
        withRestoreResult(Result.success(Unit))
        val viewModel = RecoverOptionsViewModel(router, interactor)

        viewModel.onRestoreFromPasskey()
        viewModel.onRestoreFromPasskey()
        advanceUntilIdle()

        coVerify(exactly = 1) { interactor.restoreFromPasskey() }
    }

    @Test
    fun `no passkey found offers Try again and Import recovery phrase`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(PasskeyError.NotFound)

        assertActions(viewModel, tryAgain, RestoreFailedAction.ImportRecoveryPhrase)
    }

    @Test
    fun `no screen lock offers its settings and Try again`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(ScreenLockNotSetError)

        viewModel.onRetry(PasskeyRetryAction.SET_SCREEN_LOCK)

        assertActions(viewModel, setScreenLock, tryAgain)
        verify { router.openScreenLockSettings() }
    }

    @Test
    fun `a transient failure offers only Try again`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(PasskeyError.Transient(IOException("timeout")))

        assertActions(viewModel, tryAgain, secondary = null)
    }

    @Test
    fun `unavailable passkeys offer only Import recovery phrase`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(PasskeyError.Unavailable(null))

        assertActions(viewModel, RestoreFailedAction.ImportRecoveryPhrase, secondary = null)
    }

    @Test
    fun `a cancelled passkey sheet returns to the options`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(PasskeyError.Cancelled)

        assertEquals(RecoverOptionsUiState.Options(isPasskeyRestoreAvailable = true), viewModel.state.value)
    }

    @Test
    fun `Try again restores again`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(PasskeyError.NotFound)
        withRestoreResult(Result.success(Unit))

        viewModel.onRetry(PasskeyRetryAction.TRY_AGAIN)
        advanceUntilIdle()

        coVerify(exactly = 2) { interactor.restoreFromPasskey() }
        verify { router.backWithResult(RecoverOptionsPayload.REQUEST_KEY, RecoverOptionsPayload.Result.RESTORED) }
    }

    @Test
    fun `Import recovery phrase from a failure opens the phrase import`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(PasskeyError.NotFound)

        viewModel.onImportRecoveryPhrase()

        verify { router.openRecoverMnemonic() }
    }

    @Test
    fun `back from a failure returns to the options`() = runTest(mainDispatcher) {
        val viewModel = failedViewModel(PasskeyError.NotFound)

        viewModel.onBackClick()
        advanceUntilIdle()

        assertEquals(RecoverOptionsUiState.Options(isPasskeyRestoreAvailable = true), viewModel.state.value)
        verify(exactly = 0) { router.back() }
    }

    @Test
    fun `back from the options closes the sheet`() = runTest(mainDispatcher) {
        val viewModel = RecoverOptionsViewModel(router, interactor)

        viewModel.onBackClick()

        verify { router.back() }
    }

    private fun TestScope.failedViewModel(error: Throwable): RecoverOptionsViewModel {
        withRestoreResult(Result.failure(error))
        val viewModel = RecoverOptionsViewModel(router, interactor)
        viewModel.onRestoreFromPasskey()
        advanceUntilIdle()
        return viewModel
    }

    private fun withRestoreResult(result: Result<Unit>) {
        coEvery { interactor.restoreFromPasskey() } returns result
    }

    private fun assertActions(
        viewModel: RecoverOptionsViewModel,
        main: RestoreFailedAction,
        secondary: RestoreFailedAction?,
    ) {
        val failed = viewModel.state.value as? RecoverOptionsUiState.Failed
        assertEquals(main, failed?.mainAction)
        assertEquals(secondary, failed?.secondaryAction)
    }
}
