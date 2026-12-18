package io.paritytech.polkadotapp.chains.multiNetwork.connection.autobalance.strategy

import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.chains.multiNetwork.connection.NodeWithSaturatedUrl
import org.junit.Assert.assertEquals
import org.junit.Test

class RoundRobinStrategyTest {
    // Every app starting at the first node would put the chain's whole load on one provider,
    // and a switch away from a failing node must reach each of the others before it comes back.
    @Test
    fun `the sequence starts at the picked node and then cycles through the list`() {
        val nodes = listOf("wss://a", "wss://b", "wss://c").map { url ->
            NodeWithSaturatedUrl(Chain.Node(chainId = "chain", unformattedUrl = url, name = url, orderId = 0), url)
        }

        val sequence = RoundRobinStrategy(firstNode = { nodeCount -> nodeCount - 1 }).generateNodeSequence(nodes)

        assertEquals(listOf("wss://c", "wss://a", "wss://b", "wss://c"), sequence.take(4).map { it.saturatedUrl }.toList())
    }
}
