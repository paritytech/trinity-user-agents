package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.presentation.ui.errors.UnexpectedPresentationError
import io.paritytech.polkadotapp.test_shared.assertPresentationErrorShown
import io.paritytech.polkadotapp.test_shared.testDispatchers
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.RealRemoteConfigService
import io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags.FeatureFlagsInteractor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Test
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.CoreRemoteConfigValue
import uniffi.truapi.NativeRemoteConfigOverrideException

@OptIn(ExperimentalCoroutinesApi::class)
class FeatureFlagsViewModelTest {
    private val store = mockk<CoreRemoteConfigStore> {
        every { states() } returns emptyList()
    }
    private val dataSource = mockk<RemoteConfigDataSource> {
        every { environmentSignal } returns "nightly"
        coEvery { firebaseInstallationId() } returns Result.success("installation")
    }

    @After
    fun tearDown() = Dispatchers.resetMain()

    // An edit the core did not take leaves the row where it was, which looks like a dead control unless the screen
    // says it failed.
    @Test
    fun `an edit the core refuses is shown as an error`() = runTest {
        Dispatchers.setMain(UnconfinedTestDispatcher(testScheduler))
        val edited = CoreRemoteConfigValue.Number(1120)
        every { store.setOverride(CoreRemoteConfig.APP_UPDATE_MINIMUM_BUILD_ANDROID, edited) } throws
            NativeRemoteConfigOverrideException.NotStored("no database in /data/truapi")
        val service = RealRemoteConfigService(dataSource, testDispatchers(), mockk()) { store }
        val viewModel = FeatureFlagsViewModel(FeatureFlagsInteractor(dataSource, service), mockk(), mockk())

        viewModel.onValueEdited(CoreRemoteConfig.APP_UPDATE_MINIMUM_BUILD_ANDROID, edited)

        assertPresentationErrorShown<UnexpectedPresentationError>(viewModel)
    }
}
