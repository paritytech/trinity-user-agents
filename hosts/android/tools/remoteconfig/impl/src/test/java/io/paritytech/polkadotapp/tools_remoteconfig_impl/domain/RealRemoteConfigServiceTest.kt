package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.FlagOverrideStorage
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

class RealRemoteConfigServiceTest {
    private val dataSource = mockk<RemoteConfigDataSource> {
        coEvery { getBoolean("materials_enabled") } returns false
    }
    private val overrideStorage = mockk<FlagOverrideStorage>()
    private val service = RealRemoteConfigService(dataSource, mockk(), mockk(), overrideStorage)

    @Test
    fun `a flag overridden on the device reads as the override, not the Firebase value`() = runTest {
        coEvery { overrideStorage.overrides() } returns mapOf("materials_enabled" to true)

        assertEquals(Result.success(true), service.getBoolean("materials_enabled"))
    }
}
