package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.FlagOverrideStorage
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

class FeatureFlagsInteractorTest {
    private val dataSource = mockk<RemoteConfigDataSource> {
        every { configUpdates() } returns emptyFlow()
    }
    private val overrideStorage = mockk<FlagOverrideStorage>(relaxUnitFun = true)
    private val interactor = FeatureFlagsInteractor(dataSource, overrideStorage)

    @Test
    fun `lists only the on off values, each with the override saved on the device`() = runTest {
        coEvery { dataSource.keys() } returns setOf("materials_enabled", "identity_backend_url", "collectibles_enabled")
        coEvery { dataSource.getString("materials_enabled") } returns "false"
        coEvery { dataSource.getString("identity_backend_url") } returns "https://example.invalid"
        coEvery { dataSource.getString("collectibles_enabled") } returns "true"
        every { overrideStorage.overridesFlow() } returns flowOf(
            mapOf("materials_enabled" to true, "collectibles_enabled" to true)
        )

        assertEquals(
            listOf(
                FeatureFlag(key = "collectibles_enabled", remoteValue = true, override = true),
                FeatureFlag(key = "materials_enabled", remoteValue = false, override = true),
            ),
            interactor.flags().first()
        )
    }

    @Test
    fun `a value that differs from the Firebase one is saved as an override`() = runTest {
        coEvery { overrideStorage.overrides() } returns emptyMap()

        interactor.setValue(FeatureFlag(key = "materials_enabled", remoteValue = false, override = null), true)

        coVerify { overrideStorage.save(mapOf("materials_enabled" to true)) }
    }

    @Test
    fun `setting a flag back to the Firebase value removes its override`() = runTest {
        coEvery { overrideStorage.overrides() } returns mapOf("materials_enabled" to true)

        interactor.setValue(FeatureFlag(key = "materials_enabled", remoteValue = false, override = true), false)

        coVerify { overrideStorage.save(emptyMap()) }
    }
}
