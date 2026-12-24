package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_transactions.api.data.TransactionExtensionVersions
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.HostChain

class TrUAPIExtensionVersionsTest {
    // The core looks a chain up by its genesis hash and keeps the first map it gets. A hash the chain has left behind
    // would make it build that chain's transactions in the old format until the app is started again.
    @Test
    fun `a chain's version comes under the genesis hash the stack gives it`() = runTest {
        val genesisHash = ByteArray(32) { 7 }
        val people = mockk<HostChain> {
            every { chainId } returns "people"
            every { this@mockk.genesisHash } returns genesisHash
        }
        val versions = TrUAPIExtensionVersions(
            transactionExtensionVersions = mockk<TransactionExtensionVersions> {
                coEvery { forGeneralTransactionChains() } returns Result.success(mapOf("people" to 3.toByte()))
            },
            stackServices = mockk {
                coEvery { services() } returns Result.success(mockk { every { chains } returns listOf(people) })
            },
        )

        val answered = versions.resolve().getOrThrow().chains.map { it.genesisHash.toList() to it.extensionVersion.toInt() }

        assertEquals(listOf(genesisHash.toList() to 3), answered)
    }
}
