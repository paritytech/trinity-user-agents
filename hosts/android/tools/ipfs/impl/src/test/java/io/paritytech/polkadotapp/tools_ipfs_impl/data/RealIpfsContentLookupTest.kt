package io.paritytech.polkadotapp.tools_ipfs_impl.data

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.tools_ipfs_impl.data.config.StackIpfsGatewayUrlProvider
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.StackServices

class RealIpfsContentLookupTest {
    // The stack names its gateway as a base the CID follows directly. A slash between them asks the gateway for an
    // empty path segment, which gateways do not all serve.
    @Test
    fun `links a CID under the gateway the stack names`() = runTest {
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
        val lookup = RealIpfsContentLookup(
            gatewayUrlProvider = StackIpfsGatewayUrlProvider(mockk { coEvery { services() } returns Result.success(launched) }),
            httpClient = mockk(),
        )

        val link = lookup.getIpfsLinkFor(CID).getOrNull()

        assertEquals("https://ipfs.example/ipfs/$CID", link)
    }

    private companion object {
        const val CID = "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku"
    }
}
