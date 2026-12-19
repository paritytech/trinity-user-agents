package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.ui.errors.UnexpectedPresentationError
import io.paritytech.polkadotapp.test_shared.assertPresentationErrorShown
import io.paritytech.polkadotapp.tools_remoteconfig_api.CoreFeatureFlags
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags.FeatureFlagsInteractor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.CoreFlag
import uniffi.truapi.CoreFlagState

@OptIn(ExperimentalCoroutinesApi::class)
class FeatureFlagsViewModelTest {
    private val coreFeatureFlags = mockk<CoreFeatureFlags>()
    private val dataSource = mockk<RemoteConfigDataSource> {
        every { environmentSignal } returns "nightly"
        coEvery { firebaseInstallationId() } returns Result.success("installation")
    }

    @After
    fun tearDown() = Dispatchers.resetMain()

    // A toggle the core did not take leaves the switch where it was, which looks like a dead switch unless the
    // screen says it failed.
    @Test
    fun `a toggle the core refuses is shown as an error`() = runTest {
        Dispatchers.setMain(UnconfinedTestDispatcher(testScheduler))
        every { coreFeatureFlags.observeFlags() } returns emptyFlow()
        coEvery { coreFeatureFlags.setOverride(CoreFlag.MATERIALS_ENABLED, true) } returns
            Result.failure(IllegalStateException("override not stored"))
        val viewModel = FeatureFlagsViewModel(FeatureFlagsInteractor(dataSource, coreFeatureFlags), mockk(), mockk())

        viewModel.onFlagToggled(CoreFlag.MATERIALS_ENABLED, true)

        assertPresentationErrorShown<UnexpectedPresentationError>(viewModel)
    }

    // The first read opens the core's database off the main thread, so the screen draws before the core answers. It
    // must not say the flags could not be read until the core said so, the first frame included.
    @Test
    fun `the flags show as loading from the first frame until the core answers, and as failed once it says so`() = runTest {
        Dispatchers.setMain(StandardTestDispatcher(testScheduler))
        val answers = MutableSharedFlow<Result<List<CoreFlagState>>>()
        every { coreFeatureFlags.observeFlags() } returns answers
        val viewModel = FeatureFlagsViewModel(FeatureFlagsInteractor(dataSource, coreFeatureFlags), mockk(), mockk())
        val unavailable = IllegalStateException("core database unavailable")

        val firstFrame = viewModel.state.value.flags
        runCurrent()
        val beforeTheAnswer = viewModel.state.value.flags
        answers.emit(Result.failure(unavailable))
        runCurrent()

        assertEquals(
            Triple(LoadingState.Loading, LoadingState.Loading, LoadingState.Error(unavailable)),
            Triple(firstFrame, beforeTheAnswer, viewModel.state.value.flags)
        )
    }
}
