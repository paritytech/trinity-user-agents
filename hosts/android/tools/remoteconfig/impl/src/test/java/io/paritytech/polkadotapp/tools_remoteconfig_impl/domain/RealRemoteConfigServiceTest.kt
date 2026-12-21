package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain

import io.mockk.coEvery
import io.mockk.every
import io.mockk.just
import io.mockk.mockk
import io.mockk.runs
import io.mockk.slot
import io.mockk.verify
import io.mockk.verifyOrder
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.test_shared.assertFailureOf
import io.paritytech.polkadotapp.test_shared.testDispatchers
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.CoreRemoteConfigRawValue
import uniffi.truapi.CoreRemoteConfigState
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.CoreRemoteConfigValue
import uniffi.truapi.NativeRemoteConfigObserver
import uniffi.truapi.NativeRuntimeConfigException
import uniffi.truapi.NativeSubscription
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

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

    private val forwarded = mutableListOf<List<CoreRemoteConfigRawValue>>()
    private val observer = slot<NativeRemoteConfigObserver>()
    private val subscription = mockk<NativeSubscription>(relaxUnitFun = true)
    private val store = mockk<CoreRemoteConfigStore> {
        every { observeChanges(capture(observer)) } returns subscription
        every { states() } returns listOf(
            declared(CoreRemoteConfig.MATERIALS_ENABLED, "materials_enabled"),
            declared(CoreRemoteConfig.COLLECTIBLES_ENABLED, "collectibles_enabled"),
            declared(CoreRemoteConfig.APP_UPDATE_MINIMUM_BUILD_ANDROID, "app_update_minimum_build_android"),
            declared(CoreRemoteConfig.FUNDING_CONFIG, "funding_config"),
            declared(CoreRemoteConfig.IDENTITY_BACKEND_URL, "identity_backend_url"),
        )
        every { setRemoteValues(capture(forwarded)) } just runs
    }

    // The core keeps Firebase values in memory only, so a launch that waited for a fetch would read every key as not
    // configured until the network answered. The core parses a string by its key's type, so each goes as Remote
    // Config holds it, and a key Firebase lacks is left out for the core to read as not configured.
    @Test
    fun `forwards what the device already holds for the keys the core declares at start, without waiting for a sync`() = runTest {
        activatedValues += mapOf(
            "identity_backend_url" to "https://example.invalid",
            "materials_enabled" to "TRUE",
            "app_update_minimum_build_android" to " 1120 ",
            "not_a_core_key" to "true",
        )

        startForwarding(service())

        assertEquals(
            listOf(
                listOf(
                    CoreRemoteConfigRawValue("materials_enabled", "TRUE"),
                    CoreRemoteConfigRawValue("app_update_minimum_build_android", " 1120 "),
                    CoreRemoteConfigRawValue("identity_backend_url", "https://example.invalid"),
                )
            ),
            forwarded
        )
    }

    // App start runs the initializers on the main thread, in a scope that starts a coroutine where it is launched.
    // The first forward can decrypt overrides, which must not happen there.
    @Test
    fun `the forward at start runs on the io dispatcher, not where the app starts it`() = runTest {
        activatedValues["materials_enabled"] = "true"
        val startScope = CoroutineScope(backgroundScope.coroutineContext + UnconfinedTestDispatcher(testScheduler))

        with(ComputationalScope(startScope)) { service().initialize() }
        val forwardedWhereStarted = forwarded.toList()
        runCurrent()

        assertEquals(
            emptyList<List<CoreRemoteConfigRawValue>>() to listOf(listOf(CoreRemoteConfigRawValue("materials_enabled", "true"))),
            forwardedWhereStarted to forwarded
        )
    }

    // A reader that does not wait for the sync runs as early as the app's first screen, where an answer of not
    // configured would replace the value an earlier launch left on the device.
    @Test
    fun `a plain read made before the forward at start has landed still answers what the device holds`() = runTest {
        activatedValues["identity_backend_url"] = "https://stale.invalid"
        every { store.value(CoreRemoteConfig.IDENTITY_BACKEND_URL) } answers { lastForwarded("identity_backend_url") }
        forwardsTakeTime()
        val service = service()
        with(ComputationalScope(backgroundScope)) { service.initialize() }

        assertEquals(Result.success("https://stale.invalid"), service.getString(CoreRemoteConfig.IDENTITY_BACKEND_URL))
    }

    // A synced reader is promised the fetched value, so the core has to hold it before the sync is announced. A plain
    // reader is promised an answer at once, from what an earlier launch left on the device.
    @Test
    fun `a synced read answers from the values the sync fetched, and a plain read does not wait for them`() = runTest {
        activatedValues["identity_backend_url"] = "https://stale.invalid"
        every { store.value(CoreRemoteConfig.IDENTITY_BACKEND_URL) } answers { lastForwarded("identity_backend_url") }
        coEvery { dataSource.sync() } coAnswers {
            activatedValues["identity_backend_url"] = "https://fetched.invalid"
            Result.success(Unit)
        }
        forwardsTakeTime()
        val service = service()
        startForwarding(service)
        val plainRead = service.getString(CoreRemoteConfig.IDENTITY_BACKEND_URL)
        val syncedRead = async { service.getSyncedString(CoreRemoteConfig.IDENTITY_BACKEND_URL) }
        letForwardsLand()
        val answeredBeforeSync = syncedRead.isCompleted

        service.sync()

        assertEquals(
            Triple(Result.success("https://stale.invalid"), false, Result.success("https://fetched.invalid")),
            Triple(plainRead, answeredBeforeSync, syncedRead.await())
        )
    }

    // The forward replaces everything the core holds, so one that carried only the changed keys would take the
    // Firebase value away from every other key.
    @Test
    fun `forwards every value again when Remote Config reports changed keys`() = runTest {
        activatedValues += mapOf("materials_enabled" to "false", "collectibles_enabled" to "true")
        val service = service()
        startForwarding(service)
        service.sync()
        runCurrent()

        activatedValues["materials_enabled"] = "true"
        configUpdates.emit(setOf("materials_enabled"))
        runCurrent()

        assertEquals(
            listOf(
                CoreRemoteConfigRawValue("materials_enabled", "true"),
                CoreRemoteConfigRawValue("collectibles_enabled", "true"),
            ),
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

    // Remote Config announces a change before the forward that hands it to the core, so a read made at the
    // announcement would answer the old value and nothing would correct it.
    @Test
    fun `an observing read emits after the sync, again when its key changes and not when another key does`() = runTest {
        activatedValues += mapOf("funding_config" to "first", "identity_backend_url" to "https://example.invalid")
        every { store.value(CoreRemoteConfig.FUNDING_CONFIG) } answers { lastForwarded("funding_config") }
        forwardsTakeTime()
        val service = service()
        startForwarding(service)
        val emitted = mutableListOf<String>()
        backgroundScope.launch { service.observeString(CoreRemoteConfig.FUNDING_CONFIG).toList(emitted) }
        letForwardsLand()
        val emittedBeforeSync = emitted.toList()

        service.sync()
        letForwardsLand()
        activatedValues["identity_backend_url"] = "https://changed.invalid"
        configUpdates.emit(setOf("identity_backend_url"))
        letForwardsLand()
        observer.captured.onChange()
        runCurrent()
        activatedValues["funding_config"] = "second"
        configUpdates.emit(setOf("funding_config"))
        letForwardsLand()
        observer.captured.onChange()
        runCurrent()

        assertEquals(emptyList<String>() to listOf("first", "second"), emittedBeforeSync to emitted)
    }

    // The core applies the debug menu's override over the Firebase value, which a read of Firebase would miss.
    @Test
    fun `a synced read answers from the core's store, not from Firebase`() = runTest {
        activatedValues["materials_enabled"] = "false"
        every { store.value(CoreRemoteConfig.MATERIALS_ENABLED) } returns CoreRemoteConfigValue.Bool(true)
        val service = service()
        service.sync()

        assertEquals(Result.success(true), service.getSyncedBoolean(CoreRemoteConfig.MATERIALS_ENABLED))
    }

    // A reader gets the Kotlin type it asked for, so a key of another type has to fail at the read and not at the
    // reader's first use of the value.
    @Test
    fun `a key read as another type than the core declares fails the read`() = runTest {
        every { store.value(CoreRemoteConfig.MATERIALS_ENABLED) } returns CoreRemoteConfigValue.Bool(true)

        assertFailureOf<ClassCastException>(service().getString(CoreRemoteConfig.MATERIALS_ENABLED))
    }

    // Every synced read in the app waits on the sync, so values the core refuses must not hold the rest back.
    @Test
    fun `a forward the core refuses neither fails the sync nor stops the start`() = runTest {
        activatedValues["identity_backend_url"] = "https://example.invalid"
        every { store.setRemoteValues(any()) } throws IllegalStateException("core unavailable")
        every { store.value(CoreRemoteConfig.IDENTITY_BACKEND_URL) } returns CoreRemoteConfigValue.Text("")
        val service = service()
        startForwarding(service)

        val synced = service.sync()

        assertEquals(
            Result.success(Unit) to Result.success(""),
            synced to service.getSyncedString(CoreRemoteConfig.IDENTITY_BACKEND_URL)
        )
    }

    @Test
    fun `the first debug list waits for cached Firebase values even before startup forwarding`() = runTest {
        activatedValues["materials_enabled"] = "true"
        forwardsTakeTime()

        service().observeStates().first()

        verifyOrder {
            store.setRemoteValues(listOf(CoreRemoteConfigRawValue("materials_enabled", "true")))
            store.states()
        }
    }

    @Test
    fun `the list subscribes before the initial read and releases the subscription when collection ends`() = runTest {
        service().observeStates().first()

        verifyOrder {
            store.observeChanges(any())
            store.states()
            subscription.cancel()
            subscription.close()
        }
    }

    @Test
    fun `the list still opens when the core cannot start an observer`() = runTest {
        every { store.observeChanges(any()) } throws NativeRuntimeConfigException.RuntimeUnavailable("no worker")

        assertEquals(store.states(), service().observeStates().first())
    }

    @Test
    fun `the list only refreshes when the core reports a change`() = runTest {
        every { store.setOverride(any(), any()) } just runs
        val service = service()
        val lists = mutableListOf<List<CoreRemoteConfigState>>()
        backgroundScope.launch { service.observeStates().toList(lists) }
        runCurrent()
        val initial = store.states()

        service.sync()
        runCurrent()
        service.setOverride(CoreRemoteConfig.MATERIALS_ENABLED, CoreRemoteConfigValue.Bool(false))
        runCurrent()

        val remote = CoreRemoteConfigValue.Text("new")
        val updated = initial.map { state ->
            if (state.key == CoreRemoteConfig.FUNDING_CONFIG) state.copy(remote = remote, value = remote) else state
        }
        every { store.states() } returns updated
        observer.captured.onChange()
        runCurrent()

        assertEquals(listOf(initial, updated), lists)
    }

    private fun TestScope.service() = RealRemoteConfigService(dataSource, testDispatchers(), mockk()) { store }

    private fun TestScope.startForwarding(service: RealRemoteConfigService) {
        with(ComputationalScope(backgroundScope)) { service.initialize() }
        letForwardsLand()
    }

    // A forward that takes time lets whatever should wait for it finish first, if it does not wait.
    private fun forwardsTakeTime() {
        coEvery { dataSource.keys() } coAnswers {
            delay(1.seconds)
            activatedValues.keys.toSet()
        }
    }

    private fun TestScope.letForwardsLand() {
        advanceTimeBy(1.minutes)
        runCurrent()
    }

    private fun lastForwarded(name: String) =
        CoreRemoteConfigValue.Text(forwarded.last().single { value -> value.name == name }.raw)

    private fun declared(key: CoreRemoteConfig, name: String) = CoreRemoteConfigState(
        key = key,
        name = name,
        remote = null,
        overridden = null,
        sensitive = false,
        value = CoreRemoteConfigValue.Text(""),
    )
}
