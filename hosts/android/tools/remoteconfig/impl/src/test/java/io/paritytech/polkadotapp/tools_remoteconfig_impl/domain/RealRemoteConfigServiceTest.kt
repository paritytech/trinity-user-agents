package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkObject
import io.mockk.unmockkObject
import io.paritytech.polkadotapp.common.utils.FeatureFlags
import io.paritytech.polkadotapp.common.utils.FeatureOption
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.FlagOverrideStorage
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test

class RealRemoteConfigServiceTest {
    private val dataSource = mockk<RemoteConfigDataSource> {
        coEvery { getBoolean("materials_enabled") } returns false
    }
    private val overrideStorage = mockk<FlagOverrideStorage> {
        coEvery { overrides() } returns mapOf("materials_enabled" to true)
    }
    private val service = RealRemoteConfigService(dataSource, mockk(), mockk(), overrideStorage)

    @Before
    fun setUp() {
        mockkObject(FeatureFlags)
    }

    @After
    fun tearDown() {
        unmockkObject(FeatureFlags)
    }

    @Test
    fun `a flag overridden on the device reads as the override, not the Firebase value`() = runTest {
        every { FeatureFlags.isEnabled(FeatureOption.DEBUG_MENU) } returns true

        assertEquals(Result.success(true), service.getBoolean("materials_enabled"))
    }

    @Test
    fun `builds without the debug menu read the Firebase value whatever is saved on the device`() = runTest {
        every { FeatureFlags.isEnabled(FeatureOption.DEBUG_MENU) } returns false

        assertEquals(Result.success(false), service.getBoolean("materials_enabled"))
    }
}
