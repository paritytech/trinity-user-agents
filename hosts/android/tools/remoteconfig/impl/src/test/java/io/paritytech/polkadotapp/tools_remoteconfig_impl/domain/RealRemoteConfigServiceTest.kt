package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain

import io.mockk.coEvery
import io.mockk.every
import io.mockk.just
import io.mockk.mockk
import io.mockk.runs
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.test_shared.testDispatchers
import io.paritytech.polkadotapp.tools_remoteconfig_api.CoreFeatureFlags
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.CoreFlag
import uniffi.truapi.RemoteFlag

@OptIn(ExperimentalCoroutinesApi::class)
class RealRemoteConfigServiceTest {
    private val activatedValues = mutableMapOf<String, String>()
    private val configUpdates = MutableSharedFlow<Set<String>>()
    private val dataSource = mockk<RemoteConfigDataSource>(relaxUnitFun = true) {
        coEvery { keys() } answers { activatedValues.keys.toSet() }
        coEvery { getString(any()) } answers { activatedValues.getValue(firstArg()) }
        coEvery { sync() } returns Result.success(Unit)
        every { configUpdates() } returns configUpdates
    }

    private val forwarded = mutableListOf<List<RemoteFlag>>()
    private val coreFeatureFlags = mockk<CoreFeatureFlags> {
        every { setRemoteValues(capture(forwarded)) } just runs
    }

    // The core keeps Firebase values in memory only, so a launch that waited for a fetch would read every flag off
    // until the network answered. A build number or a URL is not an on/off value, however a lenient parse reads it.
    @Test
    fun `forwards the on off values already on the device at start, without waiting for a sync`() = runTest {
        activatedValues += mapOf(
            "materials_enabled" to "true",
            "collectibles_enabled" to "false",
            "identity_backend_url" to "https://example.invalid",
            "app_update_minimum_build_android" to "1",
            "quickjs_enabled" to "TRUE",
        )

        startForwarding(service())

        assertEquals(
            listOf(listOf(RemoteFlag("materials_enabled", true), RemoteFlag("collectibles_enabled", false))),
            forwarded
        )
    }

    // App start runs the initializers on the main thread, in a scope that starts a coroutine where it is launched.
    // The first forward opens the core's database, which must not happen there.
    @Test
    fun `the forward at start runs on the io dispatcher, not where the app starts it`() = runTest {
        activatedValues["materials_enabled"] = "true"
        val startScope = CoroutineScope(backgroundScope.coroutineContext + UnconfinedTestDispatcher(testScheduler))

        with(ComputationalScope(startScope)) { service().initialize() }
        val forwardedWhereStarted = forwarded.toList()
        runCurrent()

        assertEquals(
            emptyList<List<RemoteFlag>>() to listOf(listOf(RemoteFlag("materials_enabled", true))),
            forwardedWhereStarted to forwarded
        )
    }

    // A synced reader is promised the fetched value, so the core has to hold it before the sync is announced.
    @Test
    fun `a synced flag read answers from the values the sync fetched`() = runTest {
        activatedValues["collectibles_enabled"] = "false"
        every { coreFeatureFlags.isEnabled(CoreFlag.COLLECTIBLES_ENABLED) } answers {
            forwarded.last().single { value -> value.key == "collectibles_enabled" }.enabled
        }
        coEvery { dataSource.sync() } coAnswers {
            activatedValues["collectibles_enabled"] = "true"
            Result.success(Unit)
        }
        coEvery { dataSource.keys() } coAnswers {
            yield()
            activatedValues.keys.toSet()
        }
        val service = service()
        val read = async { service.getSyncedFlag(CoreFlag.COLLECTIBLES_ENABLED) }
        runCurrent()
        val answeredBeforeSync = read.isCompleted

        service.sync()

        assertEquals(false to Result.success(true), answeredBeforeSync to read.await())
    }

    // The forward replaces everything the core holds, so one that carried only the changed keys would take the
    // Firebase value away from every other flag.
    @Test
    fun `forwards every on off value again when Remote Config reports changed keys`() = runTest {
        activatedValues += mapOf("materials_enabled" to "false", "collectibles_enabled" to "true")
        val service = service()
        startForwarding(service)
        service.sync()
        runCurrent()

        activatedValues["materials_enabled"] = "true"
        configUpdates.emit(setOf("materials_enabled"))
        runCurrent()

        assertEquals(
            listOf(RemoteFlag("materials_enabled", true), RemoteFlag("collectibles_enabled", true)),
            forwarded.last()
        )
    }

    // The listener fetches and activates on its own. Before the first sync has set the environment signal, that
    // fetch would activate values picked without it.
    @Test
    fun `listens for changed keys only once the first sync is done`() = runTest {
        val service = service()
        startForwarding(service)
        verify(exactly = 0) { dataSource.configUpdates() }

        service.sync()
        runCurrent()

        verify(exactly = 1) { dataSource.configUpdates() }
    }

    // The core applies the debug menu's override over the Firebase value, which a read of Firebase would miss.
    @Test
    fun `a synced flag read answers from the core's flags, not from Firebase`() = runTest {
        activatedValues["materials_enabled"] = "false"
        every { coreFeatureFlags.isEnabled(CoreFlag.MATERIALS_ENABLED) } returns true
        val service = service()
        service.sync()

        assertEquals(Result.success(true), service.getSyncedFlag(CoreFlag.MATERIALS_ENABLED))
    }

    // Every synced read in the app waits on the sync, so flags the core refuses must not hold the rest back.
    @Test
    fun `a forward the core refuses neither fails the sync nor stops the start`() = runTest {
        activatedValues["identity_backend_url"] = "https://example.invalid"
        every { coreFeatureFlags.setRemoteValues(any()) } throws IllegalStateException("core unavailable")
        val service = service()
        startForwarding(service)

        val synced = service.sync()

        assertEquals(
            Result.success(Unit) to Result.success("https://example.invalid"),
            synced to service.getSyncedString("identity_backend_url")
        )
    }

    private fun TestScope.service() = RealRemoteConfigService(dataSource, testDispatchers(), mockk(), coreFeatureFlags)

    private fun TestScope.startForwarding(service: RealRemoteConfigService) {
        with(ComputationalScope(backgroundScope)) { service.initialize() }
        runCurrent()
    }
}
