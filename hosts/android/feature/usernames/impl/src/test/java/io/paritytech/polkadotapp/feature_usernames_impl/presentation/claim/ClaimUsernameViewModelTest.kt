package io.paritytech.polkadotapp.feature_usernames_impl.presentation.claim

import androidx.lifecycle.SavedStateHandle
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.AccountOnboardingStatus
import io.paritytech.polkadotapp.feature_usernames_impl.domain.error.UsernameFlowError
import io.paritytech.polkadotapp.feature_usernames_impl.domain.interactor.UsernamesClaimInteractor
import io.paritytech.polkadotapp.feature_usernames_impl.domain.model.ClaimUsernameOutcome
import io.paritytech.polkadotapp.feature_usernames_impl.domain.model.UsernameAvailabilityState
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.UsernamesRouter
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Before
import org.junit.Test
import org.mockito.ArgumentCaptor
import org.mockito.Mockito.mock
import org.mockito.Mockito.never
import org.mockito.Mockito.times
import org.mockito.Mockito.verify

private const val USERNAME = "alicent"

class ClaimUsernameViewModelTest {
    private val router: UsernamesRouter = mock(UsernamesRouter::class.java)
    private val interactor: UsernamesClaimInteractor = mock(UsernamesClaimInteractor::class.java)

    // viewModelScope runs on Dispatchers.Main, and the availability pipeline debounces by 300ms.
    private val testScope = TestScope()
    private val mainDispatcher = StandardTestDispatcher(testScope.testScheduler)

    @Before
    fun setUp() {
        Dispatchers.setMain(mainDispatcher)
        whenever(interactor.observeAccountOnboardingStatus()).thenReturn(flowOf(AccountOnboardingStatus.EMPTY))
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    @Test
    fun `availability failure surfaces an inline error instead of a dead button`() = runTest(mainDispatcher) {
        // The reported bug: the failure was swallowed with Timber.d, the state stayed NEUTRAL,
        // and the claim button sat disabled with nothing drawn on the field.
        whenever(availabilityCheck())
            .thenReturn(Result.failure(UsernameFlowError.VerificationUnavailable))

        val viewModel = createViewModel()
        viewModel.onUsernameChanged(USERNAME)
        advanceUntilIdle()

        assertEquals(
            ClaimUsernameFieldState.Error(UsernameFlowError.VerificationUnavailable),
            viewModel.state.value.fieldState
        )
        assertEquals(false, viewModel.state.value.claimButtonEnabled)
    }

    @Test
    fun `a failed pre-claim recheck does not report the username as taken`() = runTest(mainDispatcher) {
        // Item A: the re-check used .getOrDefault(false), so a network blip rendered as "Taken".
        whenever(interactor.areAccountsInitialized()).thenReturn(true)
        whenever(availabilityCheck())
            .thenReturn(Result.failure(UsernameFlowError.NoConnection))

        val viewModel = createViewModel()
        viewModel.onUsernameChanged(USERNAME)
        advanceUntilIdle()
        viewModel.onClaimClicked()
        advanceUntilIdle()

        assertEquals(
            ClaimUsernameFieldState.Error(UsernameFlowError.NoConnection),
            viewModel.state.value.fieldState
        )
        assertEquals(ClaimUsernameProgress.NONE, viewModel.state.value.progress)
        verify(interactor, never()).claimUsername(any(), any())
    }

    @Test
    fun `the typed-username check reports into the screen's staleness report`() = runTest(mainDispatcher) {
        givenUsernameAvailable()

        val viewModel = createViewModel()
        viewModel.onUsernameChanged(USERNAME)
        advanceUntilIdle()

        assertSame(viewModel.stalenessReport, capturedCollectors(checks = 1).single())
    }

    @Test
    fun `the pre-claim recheck stays out of the screen's staleness report`() = runTest(mainDispatcher) {
        givenAccounts(initialized = true)
        givenClaimSucceeds()

        val viewModel = createViewModel()
        claimWith(viewModel)

        val expected = listOf(viewModel.stalenessReport, StalenessReportCollector.NoOp)
        assertEquals(expected, capturedCollectors(checks = 2))
    }

    @Test
    fun `an unattestable device is sent to the claim unavailable screen`() = runTest(mainDispatcher) {
        givenClaimFails(UsernameFlowError.VerificationUnavailable)

        claimWith(createViewModel())

        verify(router).openClaimUnavailable()
        verify(router, never()).openIntegrityFailed()
    }

    @Test
    fun `a rejected device is sent to the integrity failed screen`() = runTest(mainDispatcher) {
        givenClaimFails(UsernameFlowError.VerificationRejected)

        claimWith(createViewModel())

        verify(router).openIntegrityFailed()
        verify(router, never()).openClaimUnavailable()
    }

    @Test
    fun `backing out shows no error at all`() = runTest(mainDispatcher) {
        whenever(availabilityCheck())
            .thenReturn(Result.failure(UsernameFlowError.Cancelled))

        val viewModel = createViewModel()
        viewModel.onUsernameChanged(USERNAME)
        advanceUntilIdle()

        assertEquals(ClaimUsernameFieldState.Neutral, viewModel.state.value.fieldState)
        assertEquals(ClaimUsernameProgress.NONE, viewModel.state.value.progress)
    }

    @Test
    fun `a transport failure at claim time stays on the field`() = runTest(mainDispatcher) {
        givenClaimFails(UsernameFlowError.NoConnection)

        val viewModel = createViewModel()
        claimWith(viewModel)

        assertEquals(
            ClaimUsernameFieldState.Error(UsernameFlowError.NoConnection),
            viewModel.state.value.fieldState
        )
        verify(router, never()).openIntegrityFailed()
        verify(router, never()).openClaimUnavailable()
    }

    @Test
    fun `existing accounts claim right away without opening wallet creation`() = runTest(mainDispatcher) {
        givenAccounts(initialized = true)
        givenClaimSucceeds()

        claimWith(createViewModel())

        verify(interactor).claimUsername(any(), any())
        verifyNoWalletCreationOpened()
    }

    @Test
    fun `no accounts with passkeys available opens Create wallet`() = runTest(mainDispatcher) {
        givenAccounts(initialized = false)
        givenPasskeyWalletAvailable(true)
        givenUsernameAvailable()

        claimWith(createViewModel())

        verify(router).openCreateWallet()
        verify(router, never()).openWriteDownPhrase()
        verify(interactor, never()).claimUsername(any(), any())
    }

    @Test
    fun `no accounts without passkeys opens Write down phrase`() = runTest(mainDispatcher) {
        givenAccounts(initialized = false)
        givenPasskeyWalletAvailable(false)
        givenUsernameAvailable()

        claimWith(createViewModel())

        verify(router).openWriteDownPhrase()
        verify(router, never()).openCreateWallet()
        verify(interactor, never()).claimUsername(any(), any())
    }

    @Test
    fun `a created wallet claims the username`() = runTest(mainDispatcher) {
        givenClaimSucceeds()
        val viewModel = createViewModel()
        viewModel.onUsernameChanged(USERNAME)
        advanceUntilIdle()

        viewModel.onWalletCreated()
        advanceUntilIdle()

        verify(interactor).claimUsername(any(), any())
    }

    @Test
    fun `a restored wallet shows username recovery without claiming`() = runTest(mainDispatcher) {
        val viewModel = createViewModel()
        advanceUntilIdle()

        viewModel.onWalletRestored()
        advanceUntilIdle()

        assertEquals(ClaimUsernameProgress.RECOVERING, viewModel.state.value.progress)
        verify(interactor, never()).claimUsername(any(), any())
    }

    @Test
    fun `a wallet restored from Minimal opens in username recovery`() = runTest(mainDispatcher) {
        val viewModel = createViewModel(ClaimUsernamePayload.Restored)
        advanceUntilIdle()

        assertEquals(ClaimUsernameProgress.RECOVERING, viewModel.state.value.progress)
        verify(interactor, never()).claimUsername(any(), any())
    }

    private suspend fun givenAccounts(initialized: Boolean) {
        whenever(interactor.areAccountsInitialized()).thenReturn(initialized)
    }

    private fun givenPasskeyWalletAvailable(available: Boolean) {
        whenever(interactor.isPasskeyWalletAvailable()).thenReturn(available)
    }

    private suspend fun givenUsernameAvailable() {
        whenever(availabilityCheck())
            .thenReturn(Result.success(UsernameAvailabilityState.Available(emptyList())))
    }

    private suspend fun givenClaimSucceeds() {
        givenUsernameAvailable()
        whenever(interactor.claimUsername(any(), any())).thenReturn(ClaimUsernameOutcome.Claimed)
    }

    private fun verifyNoWalletCreationOpened() {
        verify(router, never()).openCreateWallet()
        verify(router, never()).openWriteDownPhrase()
    }

    private suspend fun givenClaimFails(error: UsernameFlowError) {
        whenever(interactor.areAccountsInitialized()).thenReturn(true)
        whenever(availabilityCheck())
            .thenReturn(Result.success(UsernameAvailabilityState.Available(emptyList())))
        whenever(interactor.claimUsername(any(), any())).thenReturn(ClaimUsernameOutcome.Failed(error))
    }

    private suspend fun capturedCollectors(checks: Int): List<StalenessReportCollector> {
        val captor = ArgumentCaptor.forClass(StalenessReportCollector::class.java)
        val verifiedInteractor = verify(interactor, times(checks))
        with(captor.capture()) { verifiedInteractor.checkUsernameAvailable(any()) }

        return captor.allValues
    }

    private suspend fun availabilityCheck(): Result<UsernameAvailabilityState> =
        with(any<StalenessReportCollector>()) { interactor.checkUsernameAvailable(any()) }

    private fun createViewModel(payload: ClaimUsernamePayload? = null) = ClaimUsernameViewModel(
        router = router,
        interactor = interactor,
        savedStateHandle = SavedStateHandle(payload?.let { mapOf(ClaimUsernamePayload.KEY to it) }.orEmpty()),
    )
}

private fun kotlinx.coroutines.test.TestScope.claimWith(viewModel: ClaimUsernameViewModel) {
    viewModel.onUsernameChanged(USERNAME)
    advanceUntilIdle()
    viewModel.onClaimClicked()
    advanceUntilIdle()
}
