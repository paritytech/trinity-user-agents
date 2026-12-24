package io.paritytech.polkadotapp.feature_products_impl.data.config

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

class RemoteConfigMaterialsSwitchTest {
    private val remoteConfig = mockk<RemoteConfigService>()
    private val switch = RemoteConfigMaterialsSwitch(remoteConfig)

    @Test
    fun `materials are on only when Remote Config reads true, and off when unset or unreadable`() = runBlocking<Unit> {
        coEvery { remoteConfig.getBoolean("materials_enabled") } returnsMany listOf(
            Result.success(true),
            Result.success(false),
            Result.failure(IllegalStateException()),
        )

        assertEquals(listOf(true, false, false), List(3) { switch.isOn() })
    }
}
