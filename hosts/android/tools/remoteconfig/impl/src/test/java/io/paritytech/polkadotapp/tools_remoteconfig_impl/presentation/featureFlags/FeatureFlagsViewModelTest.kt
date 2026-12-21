package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import io.mockk.coEvery
import io.mockk.every
import io.mockk.just
import io.mockk.mockk
import io.mockk.runs
import io.mockk.slot
import io.paritytech.polkadotapp.common.presentation.ui.errors.UnexpectedPresentationError
import io.paritytech.polkadotapp.test_shared.assertPresentationErrorShown
import io.paritytech.polkadotapp.test_shared.testDispatchers
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.RealRemoteConfigService
import io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags.FeatureFlagsInteractor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.CoreRemoteConfigState
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.CoreRemoteConfigValue
import uniffi.truapi.NativeRemoteConfigObserver
import uniffi.truapi.NativeRemoteConfigOverrideException

@OptIn(ExperimentalCoroutinesApi::class)
class FeatureFlagsViewModelTest {
    private val observer = slot<NativeRemoteConfigObserver>()
    private val store = mockk<CoreRemoteConfigStore> {
        every { observeChanges(capture(observer)) } returns mockk(relaxUnitFun = true)
        every { states() } returns emptyList()
        every { setRemoteValues(any()) } just runs
    }
    private val dataSource = mockk<RemoteConfigDataSource> {
        every { environmentSignal } returns "nightly"
        coEvery { keys() } returns emptySet()
        coEvery { firebaseInstallationId() } returns Result.success("installation")
    }
    private val materials = CoreRemoteConfigState(
        key = CoreRemoteConfig.MATERIALS_ENABLED,
        name = "materials_enabled",
        remote = CoreRemoteConfigValue.Bool(false),
        overridden = null,
        sensitive = false,
        value = CoreRemoteConfigValue.Bool(false),
    )
    private val apiKey = CoreRemoteConfigState(
        key = CoreRemoteConfig.ISSUE_PROXY_API_KEY,
        name = "issue_proxy_api_key",
        remote = CoreRemoteConfigValue.Text("firebase-secret"),
        overridden = CoreRemoteConfigValue.Text("typed-secret"),
        sensitive = true,
        value = CoreRemoteConfigValue.Text("typed-secret"),
    )
    private val allFlags = listOf(materials, apiKey)

    @After
    fun tearDown() = Dispatchers.resetMain()

    @Test
    fun `search finds a sensitive key by name without exposing its values through matches`() = runTest {
        val viewModel = viewModelWithFlags()

        val expected = mapOf(
            "  PrOxY_  " to listOf(apiKey),
            "" to allFlags,
            "secret" to emptyList(),
            "false" to emptyList(),
            " " to allFlags,
        )
        val results = expected.keys.associateWith { query ->
            viewModel.onQueryChanged(query)
            runCurrent()
            viewModel.state.value.flags
        }

        assertEquals(expected, results)
    }

    @Test
    fun `editing a matching key keeps the search and shows its updated value`() = runTest {
        val viewModel = viewModelWithFlags()
        viewModel.onQueryChanged("erial")
        val enabled = CoreRemoteConfigValue.Bool(true)
        val updated = materials.copy(overridden = enabled, value = enabled)
        every { store.setOverride(materials.key, enabled) } answers { observer.captured.onChange() }
        every { store.states() } returns listOf(updated, apiKey)

        viewModel.onValueEdited(materials.key, enabled)
        runCurrent()

        val state = viewModel.state.value
        assertEquals("erial" to listOf(updated), state.query to state.flags)
    }

    @Test
    fun `a Firebase change under an override updates the filtered row without replacing its effective value`() = runTest {
        val viewModel = viewModelWithFlags()
        viewModel.onQueryChanged("proxy")
        runCurrent()

        val updated = apiKey.copy(remote = CoreRemoteConfigValue.Text("new-secret"))
        every { store.states() } returns listOf(materials, updated)
        observer.captured.onChange()
        runCurrent()

        val state = viewModel.state.value
        assertEquals("proxy" to listOf(updated), state.query to state.flags)
    }

    @Test
    fun `clearing all overrides restores the Firebase values on the live screen`() = runTest {
        val viewModel = viewModelWithFlags()
        val restored = listOf(materials, apiKey.copy(overridden = null, value = requireNotNull(apiKey.remote)))
        every { store.states() } returns restored
        every { store.clearOverrides() } answers { observer.captured.onChange() }

        viewModel.onClearOverridesConfirmed()
        runCurrent()

        assertEquals(restored, viewModel.state.value.flags)
    }

    @Test
    fun `a failed clear leaves the overrides visible and shows an error`() = runTest {
        val viewModel = viewModelWithFlags()
        every { store.clearOverrides() } throws NativeRemoteConfigOverrideException.NotStored("storage unavailable")

        viewModel.onClearOverridesConfirmed()
        runCurrent()

        assertPresentationErrorShown<UnexpectedPresentationError>(viewModel)
        assertEquals(allFlags, viewModel.state.value.flags)
    }

    // An edit the core did not take leaves the row where it was, which looks like a dead control unless the screen
    // says it failed.
    @Test
    fun `an edit the core refuses is shown as an error`() = runTest {
        Dispatchers.setMain(UnconfinedTestDispatcher(testScheduler))
        val edited = CoreRemoteConfigValue.Number(1120)
        every { store.setOverride(CoreRemoteConfig.APP_UPDATE_MINIMUM_BUILD_ANDROID, edited) } throws
            NativeRemoteConfigOverrideException.NotStored("storage unavailable")
        val service = RealRemoteConfigService(dataSource, testDispatchers(), mockk()) { store }
        val viewModel = FeatureFlagsViewModel(FeatureFlagsInteractor(dataSource, service), mockk(), mockk())

        viewModel.onValueEdited(CoreRemoteConfig.APP_UPDATE_MINIMUM_BUILD_ANDROID, edited)

        assertPresentationErrorShown<UnexpectedPresentationError>(viewModel)
    }

    private fun TestScope.viewModelWithFlags(): FeatureFlagsViewModel {
        Dispatchers.setMain(UnconfinedTestDispatcher(testScheduler))
        every { store.states() } returns allFlags
        val service = RealRemoteConfigService(dataSource, testDispatchers(), mockk()) { store }
        val viewModel = FeatureFlagsViewModel(FeatureFlagsInteractor(dataSource, service), mockk(), mockk())
        runCurrent()
        return viewModel
    }
}
