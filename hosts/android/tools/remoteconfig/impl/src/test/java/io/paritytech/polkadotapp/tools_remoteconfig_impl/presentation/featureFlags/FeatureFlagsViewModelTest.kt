package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.presentation.ui.errors.UnexpectedPresentationError
import io.paritytech.polkadotapp.test_shared.assertPresentationErrorShown
import io.paritytech.polkadotapp.tools_remoteconfig_api.CoreFeatureFlags
import io.paritytech.polkadotapp.tools_remoteconfig_api.FeatureFlag
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags.FeatureFlagsInteractor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Before
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class FeatureFlagsViewModelTest {
    private val materials = FeatureFlag(key = "materials_enabled", remoteValue = false, override = null, value = false)
    private val coreFeatureFlags = mockk<CoreFeatureFlags> {
        every { observeFlags() } returns flowOf(listOf(materials))
    }
    private val dataSource = mockk<RemoteConfigDataSource> {
        every { environmentSignal } returns "nightly"
        coEvery { firebaseInstallationId() } returns Result.success("installation")
    }

    @Before
    fun setUp() = Dispatchers.setMain(UnconfinedTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    // A toggle the core did not take leaves the switch where it was, which looks like a dead switch unless the
    // screen says it failed.
    @Test
    fun `a toggle the core refuses is shown as an error`() = runTest {
        coEvery { coreFeatureFlags.setOverride("materials_enabled", true) } returns
            Result.failure(IllegalStateException("override not stored"))
        val viewModel = FeatureFlagsViewModel(FeatureFlagsInteractor(dataSource, coreFeatureFlags), mockk(), mockk())

        viewModel.onFlagToggled(materials, true)

        assertPresentationErrorShown<UnexpectedPresentationError>(viewModel)
    }
}
