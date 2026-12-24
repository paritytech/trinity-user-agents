package io.paritytech.polkadotapp.feature_dotns_impl.data.config

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_dotns_impl.data.contract.DotNsConfig
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.StackServices

private val RESOLVER = ByteArray(20) { 0x11 }
private val REGISTRY = ByteArray(20) { 0x10 }

class StackDotNsConfigProviderTest {
    // Names resolve through the contracts of the stack the core runs, which is where they are registered.
    @Test
    fun `resolves names through the stack's content resolver and registry`() = runTest {
        val config = configFor(registry = REGISTRY)

        assertEquals(
            listOf(RESOLVER.toDataByteArray(), REGISTRY.toDataByteArray()),
            listOf(config.resolverContractAddress, config.registryContractAddress),
        )
    }

    // A stack without a registry still resolves every name, through the content resolver alone.
    @Test
    fun `a stack that names no registry leaves every name on the content resolver`() = runTest {
        val config = configFor(registry = null)

        assertEquals(
            listOf(RESOLVER.toDataByteArray(), null),
            listOf(config.resolverContractAddress, config.registryContractAddress),
        )
    }

    private suspend fun configFor(registry: ByteArray?): DotNsConfig {
        val launched = StackServices(
            chains = emptyList(),
            hopNodes = emptyList(),
            dub = "https://dub.example/",
            turn = "https://turn.example/",
            ipfsGateway = "https://ipfs.example/ipfs/",
            dotnsContentResolver = RESOLVER,
            dotnsRegistry = registry,
            accountDataStore = null,
            coinageInstance = 0u,
            paymentAsset = null,
        )
        val provider = StackDotNsConfigProvider(mockk { coEvery { services() } returns Result.success(launched) })
        return provider.getDotNsConfig().getOrThrow()
    }
}
