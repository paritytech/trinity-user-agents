package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.CoreRemoteConfigState
import uniffi.truapi.CoreRemoteConfigValue

class FeatureFlagsStateTest {
    @Test
    fun `the API key stays hidden and a blank edit cannot overwrite it`() {
        val apiKey = CoreRemoteConfigState(
            key = CoreRemoteConfig.ISSUE_PROXY_API_KEY,
            name = "issue_proxy_api_key",
            remote = CoreRemoteConfigValue.Text("firebase-secret"),
            overridden = CoreRemoteConfigValue.Text("typed-secret"),
            sensitive = true,
            value = CoreRemoteConfigValue.Text("typed-secret"),
        )

        assertEquals(
            Triple("••••••", "••••••", ""),
            Triple(apiKey.rowText(apiKey.value), apiKey.rowText(requireNotNull(apiKey.remote)), apiKey.editorText())
        )
        assertEquals(
            listOf(null, null, CoreRemoteConfigValue.Text(" new-key ")),
            listOf(apiKey.editorText(), " \t\n", " new-key ").map(apiKey::editedValue)
        )
    }
}
