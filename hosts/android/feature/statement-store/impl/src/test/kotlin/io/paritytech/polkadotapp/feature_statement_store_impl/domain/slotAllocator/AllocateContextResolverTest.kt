package io.paritytech.polkadotapp.feature_statement_store_impl.domain.slotAllocator

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertThrows
import org.junit.Test

class AllocateContextResolverTest {
    private val knownChains = KnownChains(people = "people", assetHub = "assetHub", bulletIn = "bulletIn", hydration = null)
    private val chainRegistry: ChainRegistry = mockk {
        coEvery { getChain(any()) } throws CancellationException("teardown")
    }

    private val resolver = AllocateContextResolver(
        chainRegistry = chainRegistry,
        knownChains = knownChains,
        activePeopleCollectionUseCase = mockk(),
        currentPeriodProvider = mockk(),
    )

    @Test
    fun `propagates cancellation instead of returning a failure`() {
        assertThrows(CancellationException::class.java) {
            runBlocking { resolver.resolve() }
        }
    }
}
