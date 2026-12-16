package io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.presentation.formatters.time.TimeFormatter
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.loading.dataOrNull
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModelEvent
import io.paritytech.polkadotapp.feature_backup_api.domain.ExistingPasskeyVerificationMethod
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatus
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.BackupProgress
import io.paritytech.polkadotapp.feature_settings_impl.SettingsRouter
import io.paritytech.polkadotapp.feature_settings_impl.domain.interactors.BackupStatusInteractor
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.BackupStatusKind
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.BackupStatusUiState
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.PasskeyCheckUiState
import io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.status.models.RestoredBalanceUiState
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import kotlin.time.Instant
import io.paritytech.polkadotapp.common.R as RCommon

class BackupStatusViewModelTest {
    private val router: SettingsRouter = mockk(relaxed = true)
    private val interactor: BackupStatusInteractor = mockk()
    private val timeFormatter: TimeFormatter = mockk()

    private val mainDispatcher = StandardTestDispatcher()

    @Before
    fun setUp() {
        Dispatchers.setMain(mainDispatcher)
        every { timeFormatter.formatDate(LAST_FOUND_AT.toEpochMilliseconds()) } returns LAST_FOUND_TEXT
        withBackupProgress(BackupProgress.Completed)
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    @Test
    fun `shows each recorded status`() = runTest(mainDispatcher) {
        withPasskeyCheckOnRequest(isAvailable = false)

        for ((status, kind) in STATUS_KINDS) {
            withStatus(status)

            val viewModel = loadedViewModel()

            assertEquals(kind, uiState(viewModel).status)
        }
    }

    @Test
    fun `an unreadable status fails to load`() = runTest(mainDispatcher) {
        withPasskeyCheckOnRequest(isAvailable = false)
        every { interactor.observeStatus() } returns flowOf(Result.failure(IllegalStateException("Unreadable")))

        val state = loadedViewModel().state.value
        assertTrue("Expected an error state, got $state", state is LoadingState.Error)
    }

    @Test
    fun `shows the restored balance card only while the restored balance is pending`() = runTest(mainDispatcher) {
        withStatus(FOUND)
        withPasskeyCheckOnRequest(isAvailable = false)

        withBackupProgress(BackupProgress.Deep.Syncing)
        assertEquals(RestoredBalanceUiState(isInProgress = true), uiState(loadedViewModel()).restoredBalance)

        withBackupProgress(BackupProgress.Completed)
        assertEquals(null, uiState(loadedViewModel()).restoredBalance)
    }

    @Test
    fun `confirming the close marks the backup completed with a message`() = runTest(mainDispatcher) {
        withStatus(FOUND)
        withPasskeyCheckOnRequest(isAvailable = false)
        withBackupProgress(BackupProgress.Deep.Completed)
        every { interactor.markBackupCompleted() } returns Unit
        val viewModel = loadedViewModel()
        val events = collectEvents(viewModel)

        viewModel.onRestoredBalanceCloseConfirm()
        advanceUntilIdle()

        verify(exactly = 1) { interactor.markBackupCompleted() }
        val message = events.singleOrNull() as? BaseViewModelEvent.ResourceMessage
        assertEquals(RCommon.string.settings_backup_restored_balance_completed, message?.messageRes)
    }

    @Test
    fun `tapping update starts the deep search`() = runTest(mainDispatcher) {
        withStatus(FOUND)
        withPasskeyCheckOnRequest(isAvailable = false)
        withBackupProgress(BackupProgress.Initial.Completed)
        every { interactor.startDeepSearch() } returns Unit
        val viewModel = loadedViewModel()

        viewModel.onRestoredBalanceUpdateClick()

        verify(exactly = 1) { interactor.startDeepSearch() }
    }

    @Test
    fun `offers the passkey check with the last check date for a found passkey`() = runTest(mainDispatcher) {
        withStatus(FOUND)
        withPasskeyCheckOnRequest(isAvailable = true)

        val viewModel = loadedViewModel()

        assertEquals(PasskeyCheckUiState.Available(LAST_FOUND_TEXT), uiState(viewModel).passkeyCheck)
    }

    @Test
    fun `offers the passkey check without a date for a missing passkey`() = runTest(mainDispatcher) {
        withStatus(WalletBackupStatus.PasskeyMissing)
        withPasskeyCheckOnRequest(isAvailable = true)

        val viewModel = loadedViewModel()

        assertEquals(PasskeyCheckUiState.Available(lastCheckedText = null), uiState(viewModel).passkeyCheck)
    }

    @Test
    fun `hides the passkey check when it can't run on request`() = runTest(mainDispatcher) {
        withStatus(FOUND)
        withPasskeyCheckOnRequest(isAvailable = false)

        val viewModel = loadedViewModel()

        assertEquals(PasskeyCheckUiState.Hidden, uiState(viewModel).passkeyCheck)
    }

    @Test
    fun `hides the passkey check for phrase backups`() = runTest(mainDispatcher) {
        withPasskeyCheckOnRequest(isAvailable = true)

        for (status in listOf(WalletBackupStatus.BackedUpWithPhrase, WalletBackupStatus.ImportedPhrase)) {
            withStatus(status)

            val viewModel = loadedViewModel()

            assertEquals(PasskeyCheckUiState.Hidden, uiState(viewModel).passkeyCheck)
        }
    }

    @Test
    fun `shows Checking while the passkey check runs`() = runTest(mainDispatcher) {
        withStatus(FOUND)
        withPasskeyCheckOnRequest(isAvailable = true)
        val checkResult = withPendingPasskeyCheck()
        val viewModel = loadedViewModel()

        viewModel.onCheckPasskey()
        advanceUntilIdle()

        assertEquals(PasskeyCheckUiState.Checking, uiState(viewModel).passkeyCheck)
        checkResult.complete(Result.success(true))
    }

    @Test
    fun `offers the check again once it finishes`() = runTest(mainDispatcher) {
        withStatus(FOUND)
        withPasskeyCheckOnRequest(isAvailable = true)
        withPasskeyCheckResult(Result.success(true))
        val viewModel = loadedViewModel()

        viewModel.onCheckPasskey()
        advanceUntilIdle()

        assertEquals(PasskeyCheckUiState.Available(LAST_FOUND_TEXT), uiState(viewModel).passkeyCheck)
    }

    @Test
    fun `a double tap checks the passkey once`() = runTest(mainDispatcher) {
        withStatus(FOUND)
        withPasskeyCheckOnRequest(isAvailable = true)
        val checkResult = withPendingPasskeyCheck()
        val viewModel = loadedViewModel()

        viewModel.onCheckPasskey()
        viewModel.onCheckPasskey()
        advanceUntilIdle()
        checkResult.complete(Result.success(true))
        advanceUntilIdle()

        verifyPasskeyChecked(times = 1)
    }

    @Test
    fun `does not check the passkey when the check is hidden`() = runTest(mainDispatcher) {
        withStatus(FOUND)
        withPasskeyCheckOnRequest(isAvailable = false)
        val viewModel = loadedViewModel()

        viewModel.onCheckPasskey()
        advanceUntilIdle()

        verifyPasskeyChecked(times = 0)
    }

    @Test
    fun `a cancelled passkey sheet shows no error`() = runTest(mainDispatcher) {
        withStatus(FOUND)
        withPasskeyCheckOnRequest(isAvailable = true)
        withPasskeyCheckResult(Result.failure(PasskeyError.Cancelled))
        val viewModel = loadedViewModel()
        val events = collectEvents(viewModel)

        viewModel.onCheckPasskey()
        advanceUntilIdle()

        assertEquals(emptyList<BaseViewModelEvent>(), events)
        assertEquals(PasskeyCheckUiState.Available(LAST_FOUND_TEXT), uiState(viewModel).passkeyCheck)
    }

    @Test
    fun `a found passkey is confirmed with a message`() = runTest(mainDispatcher) {
        withStatus(FOUND)
        withPasskeyCheckOnRequest(isAvailable = true)
        withPasskeyCheckResult(Result.success(true))
        val viewModel = loadedViewModel()
        val events = collectEvents(viewModel)

        viewModel.onCheckPasskey()
        advanceUntilIdle()

        val message = events.singleOrNull() as? BaseViewModelEvent.ResourceMessage
        assertEquals(RCommon.string.settings_backup_passkey_check_found, message?.messageRes)
    }

    @Test
    fun `a missing passkey shows no message, only the missing status`() = runTest(mainDispatcher) {
        withStatus(FOUND)
        withPasskeyCheckOnRequest(isAvailable = true)
        withPasskeyCheckResult(Result.success(false))
        val viewModel = loadedViewModel()
        val events = collectEvents(viewModel)

        viewModel.onCheckPasskey()
        advanceUntilIdle()

        assertEquals(emptyList<BaseViewModelEvent>(), events)
    }

    @Test
    fun `a failed passkey check shows an error`() = runTest(mainDispatcher) {
        withStatus(FOUND)
        withPasskeyCheckOnRequest(isAvailable = true)
        withPasskeyCheckResult(Result.failure(PasskeyError.Transient(IllegalStateException("timeout"))))
        val viewModel = loadedViewModel()
        val events = collectEvents(viewModel)

        viewModel.onCheckPasskey()
        advanceUntilIdle()

        assertSinglePresentationError(events)
    }

    private fun TestScope.loadedViewModel(): BackupStatusViewModel {
        val viewModel = BackupStatusViewModel(router, interactor, timeFormatter)
        advanceUntilIdle()
        return viewModel
    }

    private fun assertSinglePresentationError(events: List<BaseViewModelEvent>) {
        val isPresentationError = events.singleOrNull() is BaseViewModelEvent.PresentationError
        assertTrue("Expected one presentation error, got $events", isPresentationError)
    }

    private fun TestScope.collectEvents(viewModel: BackupStatusViewModel): List<BaseViewModelEvent> {
        val events = mutableListOf<BaseViewModelEvent>()
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { viewModel.events.toList(events) }
        return events
    }

    private fun uiState(viewModel: BackupStatusViewModel): BackupStatusUiState {
        val state = viewModel.state.value
        return requireNotNull(state.dataOrNull) { "Expected a loaded backup status, got $state" }
    }

    private fun withStatus(status: WalletBackupStatus) {
        every { interactor.observeStatus() } returns flowOf(Result.success(status))
    }

    private fun withBackupProgress(progress: BackupProgress) {
        every { interactor.observeBackupProgress() } returns flowOf(progress)
    }

    private fun withPasskeyCheckOnRequest(isAvailable: Boolean) {
        val method = if (isAvailable) {
            ExistingPasskeyVerificationMethod.ConfirmationRequired
        } else {
            ExistingPasskeyVerificationMethod.Silent
        }
        coEvery { interactor.passkeyVerificationMethod() } returns method
    }

    private fun withPasskeyCheckResult(result: Result<Boolean>) {
        coEvery { interactor.checkPasskeyOnRequest() } returns result
    }

    private fun withPendingPasskeyCheck(): CompletableDeferred<Result<Boolean>> {
        val checkResult = CompletableDeferred<Result<Boolean>>()
        coEvery { interactor.checkPasskeyOnRequest() } coAnswers { checkResult.await() }
        return checkResult
    }

    private fun verifyPasskeyChecked(times: Int) {
        coVerify(exactly = times) { interactor.checkPasskeyOnRequest() }
    }

    private companion object {
        val LAST_FOUND_AT: Instant = Instant.fromEpochMilliseconds(1_763_000_000_000)
        const val LAST_FOUND_TEXT = "12 Nov 2026"
        val FOUND = WalletBackupStatus.BackedUpWithPasskey(LAST_FOUND_AT)
        val STATUS_KINDS = mapOf(
            FOUND to BackupStatusKind.BACKED_UP_WITH_PASSKEY,
            WalletBackupStatus.PasskeyMissing to BackupStatusKind.PASSKEY_MISSING,
            WalletBackupStatus.BackedUpWithPhrase to BackupStatusKind.BACKED_UP_WITH_PHRASE,
            WalletBackupStatus.ImportedPhrase to BackupStatusKind.IMPORTED_PHRASE,
        )
    }
}
