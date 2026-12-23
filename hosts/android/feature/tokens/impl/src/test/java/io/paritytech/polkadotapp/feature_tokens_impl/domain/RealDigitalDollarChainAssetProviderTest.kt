package io.paritytech.polkadotapp.feature_tokens_impl.domain

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.common.data.network.TestnetEnvironment
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.PaymentAsset

@OptIn(ExperimentalCoroutinesApi::class)
class RealDigitalDollarChainAssetProviderTest {
    // On a network Remote Config does not describe, the chain gets the asset only once the core has read it from the
    // chain. Features ask for it at launch, and one that failed there would not ask again.
    @Test
    fun `the asset is waited for until the chain has it`() = runTest {
        val dollar = mockk<Chain.Asset> { every { id } returns 65 }
        val chainsById = MutableStateFlow(mapOf("people" to people()))
        val provider = provider(chainsById, stackAsset = mockk())

        val asset = async { provider.asset() }
        runCurrent()
        val answeredEarly = asset.isCompleted
        chainsById.value = mapOf("people" to people(dollar))

        assertEquals(Pair(false, dollar), Pair(answeredEarly, asset.await()))
    }

    // The core never reads an asset the stack does not name, so waiting for it would leave the screen loading for good.
    @Test
    fun `an asset nobody names fails rather than waits`() = runTest {
        val provider = provider(MutableStateFlow(mapOf("people" to people())), stackAsset = null)

        val asset = async { runCatching { provider.asset() } }
        runCurrent()

        assertEquals(Pair(true, true), Pair(asset.isCompleted, asset.isCompleted && asset.await().isFailure))
        asset.cancel()
    }

    private fun provider(chainsById: MutableStateFlow<Map<String, Chain>>, stackAsset: PaymentAsset?) =
        RealDigitalDollarChainAssetProvider(
            knownChains = KnownChains(people = "people", assetHub = "hub", bulletIn = "bulletin"),
            chainRegistry = mockk { every { this@mockk.chainsById } returns chainsById },
            testnetEnvironment = TestnetEnvironment.TESTNET,
            stackServices = mockk {
                coEvery { services() } returns Result.success(mockk { every { paymentAsset } returns stackAsset })
            },
        )

    private fun people(vararg listed: Chain.Asset): Chain = mockk {
        every { assets } returns listed.toList()
        every { assetsById } returns listed.associateBy { it.id }
    }
}
