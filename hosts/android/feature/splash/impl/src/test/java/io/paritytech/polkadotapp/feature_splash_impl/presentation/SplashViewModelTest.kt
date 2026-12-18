package io.paritytech.polkadotapp.feature_splash_impl.presentation

import io.mockk.Called
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.feature_splash_impl.domain.SplashInteractor
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.AccountOnboardingStatus
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test

class SplashViewModelTest {
    private val router = mockk<SplashRouter>(relaxed = true)
    private val interactor = mockk<SplashInteractor>(relaxed = true) {
        every { observeAccountOnboardingStatus() } returns flowOf(AccountOnboardingStatus.EMPTY)
    }

    @Before
    fun setUp() {
        Dispatchers.setMain(UnconfinedTestDispatcher())
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    // Every feature past the splash runs on the stack's services, and this launch cannot read them again, so the app
    // stops here and says why rather than open screens that would fail one by one.
    @Test
    fun `a launch without its services stays on the splash and says so`() {
        coEvery { interactor.hasStackServices() } returns false

        val viewModel = SplashViewModel(interactor, router, mockk(relaxed = true))

        assertEquals(SplashState.ServicesUnavailable, viewModel.state.value)
        verify { router wasNot Called }
    }

    @Test
    fun `a launch with its services opens the first screen`() {
        coEvery { interactor.hasStackServices() } returns true

        SplashViewModel(interactor, router, mockk(relaxed = true))

        verify { router.openThemeSelection() }
    }
}
