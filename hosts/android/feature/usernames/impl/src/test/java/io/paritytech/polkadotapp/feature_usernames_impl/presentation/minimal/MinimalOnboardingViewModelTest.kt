package io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal

import io.mockk.Runs
import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.coVerifyOrder
import io.mockk.every
import io.mockk.just
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.design.theme.AppThemeSelector
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.AccountOnboardingStatus
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import io.paritytech.polkadotapp.feature_usernames_impl.domain.error.UsernameFlowError
import io.paritytech.polkadotapp.feature_usernames_impl.domain.minimalOnboarding.MinimalOnboardingInteractor
import io.paritytech.polkadotapp.feature_usernames_impl.domain.model.ClaimUsernameOutcome
import io.paritytech.polkadotapp.feature_usernames_impl.domain.model.UsernameAvailabilityState
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.UsernamesRouter
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test

private const val TYPED_NAME = "alicent"
private val FREE_DIGITS = UsernameAvailabilityState.Available(listOf("07"))

class MinimalOnboardingViewModelTest {
    private val router: UsernamesRouter = mockk(relaxed = true)
    private val interactor: MinimalOnboardingInteractor = mockk()
    private val appThemeSelector: AppThemeSelector = mockk(relaxed = true)
    private val onboardingStatus = MutableStateFlow(AccountOnboardingStatus.EMPTY)

    private val testScope = TestScope()
    private val mainDispatcher = StandardTestDispatcher(testScope.testScheduler)

    @Before
    fun setUp() {
        Dispatchers.setMain(mainDispatcher)
        coEvery { interactor.checkName(any()) } returns Result.success(FREE_DIGITS)
        every { interactor.observeOnboardingStatus() } returns onboardingStatus
        coEvery { interactor.hasAccount() } returns false
        every { interactor.canCreatePasskeyWallet() } returns true
        coEvery { interactor.markAccountNew() } just Runs
        coEvery { interactor.claim(any(), any()) } returns ClaimUsernameOutcome.Claimed
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    @Test
    fun `a generated name moves to a free number and says nothing when it is available`() = runTest(mainDispatcher) {
        val viewModel = MinimalOnboardingViewModel(router, interactor, appThemeSelector)
        advanceUntilIdle()

        assertEquals(Shown(NameStatus.AVAILABLE, hint = null, canContinue = true), viewModel.shown())
        assertEquals(7, viewModel.state.value.digits)
    }

    @Test
    fun `a typed name waits for the typing to pause, then says it is taken`() = runTest(mainDispatcher) {
        coEvery { interactor.checkName(TYPED_NAME) } returns Result.success(UsernameAvailabilityState.Taken)
        val viewModel = createSettledViewModel()

        viewModel.onNameChanged(TYPED_NAME)
        advanceTimeBy(300)

        assertEquals(Shown(NameStatus.CHECKING, NameHint.CHECKING, canContinue = false), viewModel.shown())
        coVerify(exactly = 0) { interactor.checkName(TYPED_NAME) }

        advanceUntilIdle()

        assertEquals(Shown(NameStatus.TAKEN, NameHint.TAKEN, canContinue = false), viewModel.shown())
    }

    @Test
    fun `a name under six characters is never sent to the backend`() = runTest(mainDispatcher) {
        val viewModel = createSettledViewModel()

        viewModel.onNameChanged("Ali-ce")
        advanceUntilIdle()

        assertEquals("alice", viewModel.state.value.name)
        assertEquals(Shown(NameStatus.TOO_SHORT, NameHint.TOO_SHORT, canContinue = false), viewModel.shown())
        coVerify(exactly = 0) { interactor.checkName("alice") }
    }

    @Test
    fun `a typed number that is not free makes the name read as taken instead of moving`() = runTest(mainDispatcher) {
        val viewModel = createSettledViewModel()
        viewModel.onNameChanged(TYPED_NAME)
        advanceUntilIdle()

        viewModel.onDigitsEntered(42)
        advanceUntilIdle()

        assertEquals(42, viewModel.state.value.digits)
        assertEquals(Shown(NameStatus.TAKEN, NameHint.TAKEN, canContinue = false), viewModel.shown())

        viewModel.onDigitsEntered(7)
        advanceUntilIdle()

        assertEquals(Shown(NameStatus.AVAILABLE, NameHint.AVAILABLE, canContinue = true), viewModel.shown())
        coVerify(exactly = 1) { interactor.checkName(TYPED_NAME) }
    }

    @Test
    fun `a failed check of a typed name is said but does not block continuing`() = runTest(mainDispatcher) {
        coEvery { interactor.checkName(TYPED_NAME) } returns Result.failure(UsernameFlowError.NoConnection)
        val viewModel = createSettledViewModel()

        viewModel.onNameChanged(TYPED_NAME)
        advanceUntilIdle()

        assertEquals(Shown(NameStatus.FAILED, NameHint.FAILED, canContinue = true), viewModel.shown())
    }

    @Test
    fun `without a wallet, continuing makes one with a passkey and claims the shown name once it is back`() =
        runTest(mainDispatcher) {
            val viewModel = createViewModelShowing(TYPED_NAME)

            viewModel.onContinue()
            advanceUntilIdle()

            verify(exactly = 1) { router.openCreateWallet() }
            coVerify(exactly = 0) { interactor.claim(any(), any()) }
            assertEquals(AccountCreation.Idle, viewModel.state.value.creation)

            viewModel.onWalletCreated()
            advanceUntilIdle()

            coVerifyOrder {
                interactor.markAccountNew()
                interactor.claim(TYPED_NAME, "07")
            }
            assertEquals(Shown(NameStatus.AVAILABLE, NameHint.CREATING, canContinue = false), viewModel.shown())
        }

    @Test
    fun `without passkeys the wallet is made from a written-down phrase`() = runTest(mainDispatcher) {
        every { interactor.canCreatePasskeyWallet() } returns false
        val viewModel = createViewModelShowing(TYPED_NAME)

        viewModel.onContinue()
        advanceUntilIdle()

        verify(exactly = 1) { router.openWriteDownPhrase() }
        verify(exactly = 0) { router.openCreateWallet() }
    }

    @Test
    fun `a wallet made on an earlier try is claimed with, once, without making a second one`() = runTest(mainDispatcher) {
        coEvery { interactor.hasAccount() } returns true
        val viewModel = createViewModelShowing(TYPED_NAME)

        viewModel.onContinue()
        viewModel.onContinue()
        advanceUntilIdle()

        coVerify(exactly = 1) { interactor.claim(TYPED_NAME, "07") }
        verify(exactly = 0) { router.openCreateWallet() }
        verify(exactly = 0) { router.openWriteDownPhrase() }
    }

    @Test
    fun `a check that moves the number stops Continue, so the new number is seen before it is claimed`() =
        runTest(mainDispatcher) {
            val answer = CompletableDeferred<Result<UsernameAvailabilityState>>()
            coEvery { interactor.checkName(any()) } coAnswers { answer.await() }
            val viewModel = MinimalOnboardingViewModel(router, interactor, appThemeSelector)
            advanceUntilIdle()
            val shownDigits = viewModel.state.value.digits
            val otherDigits = if (shownDigits == 50) 51 else 50

            viewModel.onContinue()
            advanceUntilIdle()
            assertEquals(AccountCreation.Running, viewModel.state.value.creation)

            answer.complete(Result.success(UsernameAvailabilityState.Available(listOf(otherDigits.asDigitsText()))))
            advanceUntilIdle()

            assertEquals(Pair(otherDigits, AccountCreation.Idle), viewModel.state.value.let { Pair(it.digits, it.creation) })
            coVerify(exactly = 0) { interactor.hasAccount() }
        }

    @Test
    fun `a check that keeps failing holds Continue and asks to try again`() = runTest(mainDispatcher) {
        coEvery { interactor.checkName(TYPED_NAME) } returns Result.failure(UsernameFlowError.NoConnection)
        val viewModel = createViewModelShowing(TYPED_NAME)

        viewModel.onContinue()
        advanceUntilIdle()

        assertEquals(Shown(NameStatus.FAILED, NameHint.CHECK_FAILED_RETRY, canContinue = true), viewModel.shown())
        coVerify(exactly = 2) { interactor.checkName(TYPED_NAME) }
        coVerify(exactly = 0) { interactor.hasAccount() }
    }

    @Test
    fun `a failed claim says so until the name or number changes`() = runTest(mainDispatcher) {
        coEvery { interactor.hasAccount() } returns true
        coEvery { interactor.claim(any(), any()) } returns ClaimUsernameOutcome.Failed(UsernameFlowError.NoConnection)
        val viewModel = createViewModelShowing(TYPED_NAME)

        viewModel.onContinue()
        advanceUntilIdle()

        assertEquals(Shown(NameStatus.AVAILABLE, NameHint.NOT_CREATED, canContinue = true), viewModel.shown())

        viewModel.onDigitsEntered(7)
        advanceUntilIdle()

        assertEquals(Shown(NameStatus.AVAILABLE, NameHint.AVAILABLE, canContinue = true), viewModel.shown())
    }

    @Test
    fun `a number claimed meanwhile moves to a fresh one and waits for another Continue`() = runTest(mainDispatcher) {
        coEvery { interactor.hasAccount() } returns true
        coEvery { interactor.claim(any(), any()) } returns ClaimUsernameOutcome.SuffixTaken(listOf("11"))
        val viewModel = createViewModelShowing(TYPED_NAME)

        viewModel.onContinue()
        advanceUntilIdle()

        assertEquals(11, viewModel.state.value.digits)
        assertEquals(Shown(NameStatus.AVAILABLE, NameHint.NEW_NUMBER, canContinue = true), viewModel.shown())
    }

    @Test
    fun `a device the backend cannot verify is sent to the claim unavailable screen`() = runTest(mainDispatcher) {
        coEvery { interactor.hasAccount() } returns true
        coEvery { interactor.claim(any(), any()) } returns
            ClaimUsernameOutcome.Failed(UsernameFlowError.VerificationUnavailable)
        val viewModel = createViewModelShowing(TYPED_NAME)

        viewModel.onContinue()
        advanceUntilIdle()

        verify(exactly = 1) { router.openClaimUnavailable() }
    }

    @Test
    fun `a claimed name goes on to the main screen and a queued one to the queue`() = runTest(mainDispatcher) {
        createSettledViewModel()
        val claimed = Username.fromParts(TYPED_NAME, 7)

        onboardingStatus.value = AccountOnboardingStatus(accountCreated = true, usernameClaimed = null, queuedUsername = claimed)
        advanceUntilIdle()
        onboardingStatus.value = AccountOnboardingStatus(accountCreated = true, usernameClaimed = claimed, queuedUsername = null)
        advanceUntilIdle()

        verify(exactly = 1) { router.openRegistrationQueue() }
        verify(exactly = 1) { router.openMain() }
    }

    private fun TestScope.createViewModelShowing(name: String): MinimalOnboardingViewModel =
        createSettledViewModel().also {
            it.onNameChanged(name)
            advanceUntilIdle()
        }

    private fun TestScope.createSettledViewModel(): MinimalOnboardingViewModel =
        MinimalOnboardingViewModel(router, interactor, appThemeSelector).also { advanceUntilIdle() }

    private fun MinimalOnboardingViewModel.shown(): Shown = with(state.value) { Shown(status, hint, canContinue) }

    private data class Shown(val status: NameStatus, val hint: NameHint?, val canContinue: Boolean)
}
