package io.paritytech.polkadotapp.feature_products_impl.data.config

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.CoreRemoteConfig

// The core reads the names, dropping repeats and the ones that are not product ids; this only takes them out of the JSON.
class RemoteConfigFundingProvidersConfigTest {
    private val remoteConfig = mockk<RemoteConfigService>()
    private val config = RemoteConfigFundingProvidersConfig(remoteConfig)

    @Test
    fun `lists the configured names in order on every refresh`() = runTest {
        remoteConfigEmits(
            """{ "onrampUrl": "legacy.dot", "providers": ["ramp", "other"] }""",
            """{ "providers": ["ramp"] }""",
        )

        assertEquals(listOf(listOf("ramp", "other"), listOf("ramp")), config.publishedNames().toList())
    }

    @Test
    fun `skips a value that does not decode`() = runTest {
        remoteConfigEmits(
            "not json",
            """{ "onrampUrl": "legacy.dot" }""",
            """{ "providers": [null, "other"] }""",
            """{ "providers": ["ramp"] }""",
        )

        assertEquals(listOf(listOf("ramp")), config.publishedNames().toList())
    }

    private fun remoteConfigEmits(vararg values: String) {
        every { remoteConfig.observeString(CoreRemoteConfig.FUNDING_CONFIG) } returns flowOf(*values)
    }
}
