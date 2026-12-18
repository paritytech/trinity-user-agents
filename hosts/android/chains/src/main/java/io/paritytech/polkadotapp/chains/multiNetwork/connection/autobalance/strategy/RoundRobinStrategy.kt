package io.paritytech.polkadotapp.chains.multiNetwork.connection.autobalance.strategy

import io.paritytech.polkadotapp.chains.multiNetwork.connection.NodeWithSaturatedUrl
import io.paritytech.polkadotapp.common.utils.cycle
import kotlin.random.Random

class RoundRobinStrategy(
    private val firstNode: (nodeCount: Int) -> Int = { Random.nextInt(it) },
) : AutoBalanceStrategy {
    // Starting every app at the first node would put the chain's whole load on one provider.
    override fun generateNodeSequence(defaultNodes: List<NodeWithSaturatedUrl>): Sequence<NodeWithSaturatedUrl> {
        if (defaultNodes.isEmpty()) return emptySequence()

        val start = firstNode(defaultNodes.size)
        return (defaultNodes.drop(start) + defaultNodes.take(start)).cycle()
    }
}
