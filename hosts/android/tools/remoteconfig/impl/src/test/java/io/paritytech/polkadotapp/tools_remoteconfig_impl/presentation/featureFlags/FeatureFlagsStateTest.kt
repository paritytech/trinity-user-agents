package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.CoreRemoteConfigState
import uniffi.truapi.CoreRemoteConfigValue

class FeatureFlagsStateTest {
    // The screen is shown to whoever holds the phone and lands in screenshots of bug reports, so the one secret in
    // Remote Config must reach neither a row nor the editor's field.
    @Test
    fun `a sensitive key shows dots for a value it holds and starts its editor empty`() {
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
    }

    @Test
    fun `the blank editor cannot overwrite a sensitive value`() {
        val apiKey = CoreRemoteConfigState(
            key = CoreRemoteConfig.ISSUE_PROXY_API_KEY,
            name = "issue_proxy_api_key",
            remote = CoreRemoteConfigValue.Text("firebase-secret"),
            overridden = null,
            sensitive = true,
            value = CoreRemoteConfigValue.Text("firebase-secret"),
        )

        assertEquals(
            listOf(null, null, CoreRemoteConfigValue.Text(" new-key ")),
            listOf(apiKey.editorText(), " \t\n", " new-key ").map(apiKey::editedValue)
        )
    }

    // The chain list is tens of kilobytes of JSON. A row that laid all of it out would stall the list, while the
    // editor needs all of it to change one field.
    @Test
    fun `a row shows the start of a long value and the editor gets all of it`() {
        val chainsJson = "[" + "{\"chainId\":\"0x00\"},".repeat(3_000) + "]"
        val chains = CoreRemoteConfigState(
            key = CoreRemoteConfig.CHAINS_V2,
            name = "chains_v2",
            remote = CoreRemoteConfigValue.Text(chainsJson),
            overridden = null,
            sensitive = false,
            value = CoreRemoteConfigValue.Text(chainsJson),
        )

        assertEquals(chainsJson.take(120) to chainsJson, chains.rowText(chains.value) to chains.editorText())
        assertEquals(CoreRemoteConfigValue.Text(""), chains.editedValue(""))
    }

    // A number is edited as its digits, so the editor has to start from the digits the row shows.
    @Test
    fun `a number key shows its digits in the row and in the editor`() {
        val minimumBuild = CoreRemoteConfigState(
            key = CoreRemoteConfig.APP_UPDATE_MINIMUM_BUILD_ANDROID,
            name = "app_update_minimum_build_android",
            remote = null,
            overridden = CoreRemoteConfigValue.Number(1120),
            sensitive = false,
            value = CoreRemoteConfigValue.Number(1120),
        )

        assertEquals("1120" to "1120", minimumBuild.rowText(minimumBuild.value) to minimumBuild.editorText())
        assertEquals(CoreRemoteConfigValue.Number(1121), minimumBuild.editedValue("1121"))
        assertEquals(null, minimumBuild.editedValue(""))
    }
}
