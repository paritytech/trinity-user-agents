package io.paritytech.polkadotapp.chains.multiNetwork

import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import org.junit.Assert.assertEquals
import org.junit.Test

class ChainsByIdTest {
    // A signed stack's chain that the build config gives no id is kept under `<stack key>/<role>`. The balance updates
    // look up every listed chain, so one they cannot find would stop them for all chains.
    @Test
    fun `a chain is found by its genesis hash with or without 0x and by its signed stack's id`() {
        val byGenesis = mockk<Chain>()
        val ofSignedStack = mockk<Chain>()
        val chains = ChainsById(mapOf("abab" to byGenesis, "0x4d43/Web3Storage" to ofSignedStack))

        val found = listOf("abab", "0xabab", "0x4d43/Web3Storage").map { chains[it] }

        assertEquals(listOf(byGenesis, byGenesis, ofSignedStack), found)
    }
}
