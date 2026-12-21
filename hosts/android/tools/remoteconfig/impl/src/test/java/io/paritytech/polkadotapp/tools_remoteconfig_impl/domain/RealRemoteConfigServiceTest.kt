package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain

import io.mockk.coEvery
import io.mockk.every
import io.mockk.just
import io.mockk.mockk
import io.mockk.runs
import io.mockk.slot
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.test_shared.testDispatchers
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.CoreRemoteConfigRawValue
import uniffi.truapi.CoreRemoteConfigState
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.CoreRemoteConfigValue
import uniffi.truapi.NativeRemoteConfigObserver
import uniffi.truapi.NativeSubscription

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

    private val forwarded = slot<List<CoreRemoteConfigRawValue>>()
    private val observer = slot<NativeRemoteConfigObserver>()
    private val store = mockk<CoreRemoteConfigStore> {
        every { observeChanges(capture(observer)) } returns mockk<NativeSubscription>(relaxUnitFun = true)
        every { states() } returns listOf(
            declared(CoreRemoteConfig.MATERIALS_ENABLED, "materials_enabled"),
            declared(CoreRemoteConfig.APP_UPDATE_MINIMUM_BUILD_ANDROID, "app_update_minimum_build_android"),
            declared(CoreRemoteConfig.FUNDING_CONFIG, "funding_config"),
        )
        every { setRemoteValues(capture(forwarded)) } just runs
        every { value(CoreRemoteConfig.FUNDING_CONFIG) } answers {
            CoreRemoteConfigValue.Text(forwarded.captured.single { it.name == "funding_config" }.raw)
        }
    }

    @Test
    fun `startup forwards only activated declared keys off the calling thread`() = runTest {
        activatedValues += mapOf(
            "materials_enabled" to "TRUE",
            "app_update_minimum_build_android" to " 1120 ",
            "not_a_core_key" to "true",
        )
        val startScope = CoroutineScope(backgroundScope.coroutineContext + UnconfinedTestDispatcher(testScheduler))

        with(ComputationalScope(startScope)) { service().initialize() }
        assertFalse(forwarded.isCaptured)
        runCurrent()

        assertEquals(
            listOf(
                CoreRemoteConfigRawValue("materials_enabled", "TRUE"),
                CoreRemoteConfigRawValue("app_update_minimum_build_android", " 1120 "),
            ),
            forwarded.captured
        )
    }

    @Test
    fun `the first plain read uses cached values while a synced read waits for the fetch`() = runTest {
        activatedValues["funding_config"] = "cached"
        coEvery { dataSource.keys() } coAnswers {
            yield()
            activatedValues.keys.toSet()
        }
        coEvery { dataSource.sync() } coAnswers {
            activatedValues["funding_config"] = "fetched"
            Result.success(Unit)
        }
        val service = service()
        val key = CoreRemoteConfig.FUNDING_CONFIG
        val synced = async { service.getSyncedString(key) }

        assertEquals(Result.success("cached"), service.getString(key))
        runCurrent()
        assertFalse(synced.isCompleted)
        service.sync()
        assertEquals(Result.success("fetched"), synced.await())
    }

    @Test
    fun `live updates forward a full snapshot and emit only changes to the observed key`() = runTest {
        activatedValues += mapOf("funding_config" to "first", "materials_enabled" to "false")
        val service = service()
        val emitted = mutableListOf<String>()
        with(ComputationalScope(backgroundScope)) { service.initialize() }
        backgroundScope.launch { service.observeString(CoreRemoteConfig.FUNDING_CONFIG).toList(emitted) }
        runCurrent()
        verify(exactly = 0) { dataSource.configUpdates() }
        assertEquals(emptyList<String>(), emitted)

        service.sync()
        runCurrent()
        activatedValues["materials_enabled"] = "true"
        configUpdates.emit(setOf("materials_enabled"))
        runCurrent()
        observer.captured.onChange()
        runCurrent()
        activatedValues["funding_config"] = "second"
        configUpdates.emit(setOf("funding_config"))
        runCurrent()
        observer.captured.onChange()
        runCurrent()

        assertEquals(listOf("first", "second"), emitted)
        assertEquals(
            listOf(CoreRemoteConfigRawValue("materials_enabled", "true"), CoreRemoteConfigRawValue("funding_config", "second")),
            forwarded.captured
        )
    }

    @Test
    fun `a synced read uses the override from the core even when Firebase disagrees`() = runTest {
        activatedValues["materials_enabled"] = "false"
        every { store.value(CoreRemoteConfig.MATERIALS_ENABLED) } returns CoreRemoteConfigValue.Bool(true)
        val service = service()
        service.sync()

        assertEquals(Result.success(true), service.getSyncedBoolean(CoreRemoteConfig.MATERIALS_ENABLED))
    }

    @Test
    fun `failed forwarding leaves synced reads available`() = runTest {
        every { store.setRemoteValues(any()) } throws IllegalStateException("core unavailable")
        every { store.value(CoreRemoteConfig.FUNDING_CONFIG) } returns CoreRemoteConfigValue.Text("")
        val service = service()

        assertEquals(Result.success(Unit), service.sync())
        assertEquals(Result.success(""), service.getSyncedString(CoreRemoteConfig.FUNDING_CONFIG))
    }

    private fun TestScope.service() = RealRemoteConfigService(dataSource, testDispatchers(), mockk()) { store }

    private fun declared(key: CoreRemoteConfig, name: String) = CoreRemoteConfigState(
        key = key,
        name = name,
        remote = null,
        overridden = null,
        sensitive = false,
        value = CoreRemoteConfigValue.Text(""),
    )
}
