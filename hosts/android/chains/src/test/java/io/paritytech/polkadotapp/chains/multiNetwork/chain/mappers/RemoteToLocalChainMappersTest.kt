package io.paritytech.polkadotapp.chains.multiNetwork.chain.mappers

import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainNodeRemote
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainRemote
import io.paritytech.polkadotapp.database.model.chain.ChainExternalApiLocal
import io.paritytech.polkadotapp.database.model.chain.ChainExternalApiLocal.ApiType
import io.paritytech.polkadotapp.database.model.chain.ChainNodeLocal
import org.junit.Assert.assertEquals
import org.junit.Test

private const val CHAIN_ID = "release-bulletin"
private const val NODE_A = "wss://bulletin-a.example"
private const val NODE_B = "wss://bulletin-b.example"

// The database keys a node by chain and URL, and an external API by chain, URL and type. A row listed twice would
// abort the chain sync's write and roll it back on every launch, so the wallet would keep chains it cannot update.
class RemoteToLocalChainMappersTest {
    @Test
    fun `a node listed twice is saved once`() {
        val chain = chain(
            nodes = listOf(
                ChainNodeRemote(url = NODE_A, name = "A"),
                ChainNodeRemote(url = NODE_B, name = "B"),
                ChainNodeRemote(url = NODE_A, name = "A again"),
            ),
        )

        val expected = listOf(
            ChainNodeLocal(chainId = CHAIN_ID, url = NODE_A, name = "A", orderId = 0),
            ChainNodeLocal(chainId = CHAIN_ID, url = NODE_B, name = "B", orderId = 1),
        )
        assertEquals(expected, mapRemoteNodesToLocal(chain))
    }

    // The same URL may serve two APIs, so only a URL listed twice for one type is a duplicate.
    @Test
    fun `an API URL listed twice for one type is saved once`() {
        val chain = chain(externalApi = mapOf("hop" to listOf(NODE_A, NODE_A), "indexer" to listOf(NODE_A)))

        val expected = listOf(
            ChainExternalApiLocal(chainId = CHAIN_ID, apiType = ApiType.HOP, parameters = null, url = NODE_A),
            ChainExternalApiLocal(chainId = CHAIN_ID, apiType = ApiType.UNKNOWN, parameters = null, url = NODE_A),
        )
        assertEquals(expected, mapExternalApisToLocal(chain))
    }

    private fun chain(
        nodes: List<ChainNodeRemote> = emptyList(),
        externalApi: Map<String, List<String>>? = null,
    ) = ChainRemote(
        chainId = CHAIN_ID,
        genesisHash = null,
        name = "Bulletin",
        assets = emptyList(),
        nodes = nodes,
        nodeSelectionStrategy = null,
        explorers = null,
        externalApi = externalApi,
        addressPrefix = 0,
        types = null,
        options = null,
        parentId = null,
        additional = null,
    )
}
