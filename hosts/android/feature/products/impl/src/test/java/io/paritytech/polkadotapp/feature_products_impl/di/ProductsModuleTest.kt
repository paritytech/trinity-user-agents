package io.paritytech.polkadotapp.feature_products_impl.di

import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkObject
import io.mockk.unmockkObject
import io.paritytech.polkadotapp.common.utils.FeatureFlags
import io.paritytech.polkadotapp.common.utils.FeatureOption
import io.paritytech.polkadotapp.test_shared.assertFailureOf
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.CoreRemoteConfigValue
import uniffi.truapi.NativeRemoteConfigOverrideException

class ProductsModuleTest {
    @get:Rule
    val tempFolder = TemporaryFolder()

    @Before
    fun spyOnBuildOptions() = mockkObject(FeatureFlags)

    @After
    fun restoreBuildOptions() = unmockkObject(FeatureFlags)

    // The override is the reason to open the debug menu: it has to hold after the process is gone, in the database
    // the next launch opens. On a fresh install nothing has created that database's directory yet.
    @Test
    fun `an override set on a fresh install is still there after a restart`() {
        remoteConfigStoreOfABuild(debugMenu = true).setOverride(CoreRemoteConfig.MATERIALS_ENABLED, ON)

        assertEquals(ON, remoteConfigStoreOfABuild(debugMenu = true).value(CoreRemoteConfig.MATERIALS_ENABLED))
    }

    // A release build has no screen to undo an override with, so one left by an earlier debug-menu build of the
    // same app must not decide a value there.
    @Test
    fun `a build without the debug menu ignores stored overrides and takes no new one`() {
        remoteConfigStoreOfABuild(debugMenu = true).setOverride(CoreRemoteConfig.MATERIALS_ENABLED, ON)

        val withoutDebugMenu = remoteConfigStoreOfABuild(debugMenu = false)
        val refused = runCatching { withoutDebugMenu.setOverride(CoreRemoteConfig.MATERIALS_ENABLED, ON) }

        assertFailureOf<NativeRemoteConfigOverrideException.NotAccepted>(refused)
        assertEquals(CoreRemoteConfigValue.Bool(false), withoutDebugMenu.value(CoreRemoteConfig.MATERIALS_ENABLED))
    }

    private fun remoteConfigStoreOfABuild(debugMenu: Boolean): CoreRemoteConfigStore {
        every { FeatureFlags.isEnabled(FeatureOption.DEBUG_MENU) } returns debugMenu
        return ProductsModule.provideCoreRemoteConfigStore(mockk { every { noBackupFilesDir } returns tempFolder.root })
    }

    private companion object {
        val ON = CoreRemoteConfigValue.Bool(true)
    }
}
