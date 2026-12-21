package io.paritytech.polkadotapp.feature_products_impl.di

import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkObject
import io.mockk.unmockkObject
import io.paritytech.polkadotapp.common.data.storage.preferences.encrypted.EncryptedPreferences
import io.paritytech.polkadotapp.common.utils.FeatureFlags
import io.paritytech.polkadotapp.common.utils.FeatureOption
import io.paritytech.polkadotapp.test_shared.assertFailureOf
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Before
import org.junit.Test
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.CoreRemoteConfigRawValue
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.CoreRemoteConfigValue
import uniffi.truapi.NativeRemoteConfigOverrideException

class ProductsModuleTest {
    private val slots = mutableMapOf<String, String>()
    private val preferences = mockk<EncryptedPreferences> {
        every { hasKey(any()) } answers { slots.containsKey(firstArg<String>()) }
        every { getDecryptedString(any()) } answers { slots[firstArg<String>()] }
        every { putEncryptedStringNow(any(), any()) } answers {
            val field = firstArg<String>()
            val value = secondArg<String?>()
            if (value == null) slots.remove(field) else slots[field] = value
            true
        }
    }

    @Before
    fun spyOnBuildOptions() = mockkObject(FeatureFlags)

    @After
    fun restoreBuildOptions() = unmockkObject(FeatureFlags)

    @Test
    fun `the first read after a restart sees the override until cleared without a runtime`() {
        val key = CoreRemoteConfig.APP_UPDATE_MINIMUM_BUILD_ANDROID
        val activated = listOf(CoreRemoteConfigRawValue("app_update_minimum_build_android", "120"))
        fun open() = remoteConfigStoreOfABuild(debugMenu = true).apply {
            setRemoteValues(activated)
        }

        open().use { it.setOverride(key, CoreRemoteConfigValue.Number(135)) }
        val readings = open().use { store ->
            val first = store.value(key)
            store.clearOverrides()
            listOf(first, store.value(key))
        }
        val restarted = open().use { it.value(key) }

        assertEquals(
            listOf(135L, 120L, 120L).map { CoreRemoteConfigValue.Number(it) },
            readings + restarted,
        )
    }

    @Test
    fun `when encrypted preferences cannot initialize the first read still sees activated values`() {
        every { FeatureFlags.isEnabled(FeatureOption.DEBUG_MENU) } returns true
        val store = ProductsModule.provideCoreRemoteConfigStore { error("storage unavailable") }

        store.setRemoteValues(listOf(CoreRemoteConfigRawValue("materials_enabled", "true")))

        assertEquals(ON, store.value(CoreRemoteConfig.MATERIALS_ENABLED))
    }

    @Test
    fun `a failed save keeps the activated value in memory and after restart`() {
        val key = CoreRemoteConfig.MATERIALS_ENABLED
        fun open() = remoteConfigStoreOfABuild(debugMenu = true).apply {
            setRemoteValues(listOf(CoreRemoteConfigRawValue("materials_enabled", "true")))
        }

        val store = open()
        every { preferences.putEncryptedStringNow(any(), any()) } returns false

        val save = runCatching { store.setOverride(key, CoreRemoteConfigValue.Bool(false)) }

        assertFailureOf<NativeRemoteConfigOverrideException.NotStored>(save)
        assertEquals(ON to ON, store.value(key) to open().value(key))
    }

    @Test
    fun `editing another key cannot overwrite an unreadable override map`() {
        val store = remoteConfigStoreOfABuild(debugMenu = true)
        store.setOverride(CoreRemoteConfig.MATERIALS_ENABLED, ON)
        val saved = slots.toMap()
        every { preferences.getDecryptedString(any()) } returns ""

        val save = runCatching {
            store.setOverride(CoreRemoteConfig.APP_UPDATE_MINIMUM_BUILD_ANDROID, CoreRemoteConfigValue.Number(135))
        }

        assertFailureOf<NativeRemoteConfigOverrideException.NotStored>(save)
        assertEquals(saved, slots)
    }

    @Test
    fun `a failed clear leaves the saved and live override intact`() {
        val store = remoteConfigStoreOfABuild(debugMenu = true)
        val key = CoreRemoteConfig.MATERIALS_ENABLED
        store.setOverride(key, ON)
        every { preferences.putEncryptedStringNow(any(), null) } returns false

        assertFailureOf<NativeRemoteConfigOverrideException.NotStored>(runCatching { store.clearOverrides() })

        assertEquals(ON to ON, store.value(key) to remoteConfigStoreOfABuild(debugMenu = true).value(key))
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
        var accessed = false
        val store = ProductsModule.provideCoreRemoteConfigStore {
            accessed = true
            preferences
        }
        if (!debugMenu) assertFalse("a release build must not initialize override storage", accessed)
        return store
    }

    private companion object {
        val ON = CoreRemoteConfigValue.Bool(true)
    }
}
