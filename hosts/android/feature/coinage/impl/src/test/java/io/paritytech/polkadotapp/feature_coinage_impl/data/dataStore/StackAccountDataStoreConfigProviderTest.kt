package io.paritytech.polkadotapp.feature_coinage_impl.data.dataStore

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.StackServices

private val CONTRACT = ByteArray(20) { 0x12 }

class StackAccountDataStoreConfigProviderTest {
    // Installations register in, and recovery lists them from, the contract of the stack this launch runs.
    @Test
    fun `installations register in the contract the stack names`() = runBlocking<Unit> {
        val provider = providerFor(accountDataStore = CONTRACT)

        assertEquals(CONTRACT.toDataByteArray(), provider.contractAddress().getOrNull())
    }

    // A stack may name no AccountDataStore contract. Nothing is then written to a contract the stack does not name.
    @Test
    fun `a stack that names no contract gives none to register in`() = runBlocking<Unit> {
        val provider = providerFor(accountDataStore = null)

        assertEquals(true, provider.contractAddress().isFailure)
    }

    private fun providerFor(accountDataStore: ByteArray?): StackAccountDataStoreConfigProvider {
        val launched = StackServices(
            chains = emptyList(),
            hopNodes = emptyList(),
            dub = "https://dub.example/",
            turn = "https://turn.example/",
            ipfsGateway = "https://ipfs.example/ipfs/",
            dotnsContentResolver = ByteArray(20) { 0x11 },
            dotnsRegistry = null,
            accountDataStore = accountDataStore,
            coinageInstance = 0u,
            paymentAsset = null,
        )
        return StackAccountDataStoreConfigProvider(mockk { coEvery { services() } returns Result.success(launched) })
    }
}
