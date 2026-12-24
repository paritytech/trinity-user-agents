package io.paritytech.polkadotapp.chains.multiNetwork.connection.autobalance

import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.chains.multiNetwork.connection.autobalance.strategy.AutoBalanceStrategyProvider
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

class NodeAutobalancerTest {
    // A stack's descriptor may list a chain with https nodes only. The connection collects this flow in a scope that
    // nothing guards, so a failure here would end the app, at every launch while the chain is listed.
    @Test
    fun `a chain without a WebSocket node has no node to connect to`() = runTest {
        val node = Chain.Node("chain", "https://rpc.example", name = "https://rpc.example", orderId = 0)
        val balancer = NodeAutobalancer(AutoBalanceStrategyProvider(), connectionSecrets = mockk())

        val urls = balancer.connectionUrlFlow(
            chainId = "chain",
            changeConnectionEventFlow = flowOf(Unit),
            availableNodesFlow = flowOf(Chain.Nodes(Chain.Nodes.NodeSelectionStrategy.UNIFORM, listOf(node))),
        ).toList()

        assertEquals(listOf(null), urls)
    }
}
