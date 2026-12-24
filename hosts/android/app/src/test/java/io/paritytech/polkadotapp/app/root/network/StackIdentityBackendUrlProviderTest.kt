package io.paritytech.polkadotapp.app.root.network

import io.mockk.coEvery
import io.mockk.mockk
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.StackServices

class StackIdentityBackendUrlProviderTest {
    // Sign-in goes through the stack's DUB and calls get their TURN credentials from the stack's TURN issuer, which
    // the stack may name apart from the DUB.
    @Test
    fun `serves the DUB and the TURN issuer the stack names`() = runTest {
        val launched = StackServices(
            chains = emptyList(),
            hopNodes = emptyList(),
            dub = "https://dub.example/",
            turn = "https://turn.example/",
            ipfsGateway = "https://ipfs.example/ipfs/",
            dotnsContentResolver = ByteArray(20) { 0x11 },
            dotnsRegistry = null,
            accountDataStore = null,
            coinageInstance = 0u,
            paymentAsset = null,
        )
        val provider = StackIdentityBackendUrlProvider(mockk { coEvery { services() } returns Result.success(launched) })

        val urls = listOf(provider.getBaseUrl().getOrNull(), provider.getTurnUrl().getOrNull())

        assertEquals(listOf("https://dub.example/", "https://turn.example/"), urls)
    }
}
