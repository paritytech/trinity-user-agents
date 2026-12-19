package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.tools_remoteconfig_api.CoreFeatureFlags
import io.paritytech.polkadotapp.tools_remoteconfig_api.FeatureFlag
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

class FeatureFlagsInteractorTest {
    private val overriddenMaterials = FeatureFlag(key = "materials_enabled", remoteValue = false, override = true, value = true)
    private val coreFeatureFlags = mockk<CoreFeatureFlags>()
    private val interactor = FeatureFlagsInteractor(mockk(), coreFeatureFlags)

    // The list is the core's: a flag Firebase lacks is still switchable, and a Firebase value the core does not
    // declare is no flag.
    @Test
    fun `lists every flag the core declares, in its order, whatever Firebase holds`() = runTest {
        val declared = listOf(
            overriddenMaterials,
            FeatureFlag(key = "quickjs_enabled", remoteValue = null, override = null, value = false),
            FeatureFlag(key = "collectibles_enabled", remoteValue = true, override = null, value = true),
        )
        every { coreFeatureFlags.observeFlags() } returns flowOf(declared)

        assertEquals(declared, interactor.flags().first())
    }

    // The core removes an override when a toggle returns the flag to the value it has without one, so the app
    // hands it every toggle, that one included.
    @Test
    fun `a toggle back to the Firebase value is handed to the core like any other`() = runTest {
        coEvery { coreFeatureFlags.setOverride(any(), any()) } returns Result.success(Unit)

        interactor.setValue(overriddenMaterials, false)

        coVerify(exactly = 1) { coreFeatureFlags.setOverride("materials_enabled", false) }
    }
}
