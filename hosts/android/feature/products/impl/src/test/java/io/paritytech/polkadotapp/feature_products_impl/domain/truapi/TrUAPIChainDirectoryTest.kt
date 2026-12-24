package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.GenesisHash
import io.paritytech.polkadotapp.chains.multiNetwork.connection.ConnectionSecrets
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_products_impl.domain.hostApi.HostApiInteractor
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test
import uniffi.truapi.HostChain
import uniffi.truapi.StackServices

private val OLD_ASSET_HUB = ByteArray(32) { 1 }
private val ASSET_HUB = ByteArray(32) { 2 }
private val PEOPLE = ByteArray(32) { 3 }

class TrUAPIChainDirectoryTest {
    // The core dials the stack's chains as soon as the runtime boots, which can be before the chain sync has written
    // them into the registry. Until then the registry still holds the chains it held before, such as Asset Hub as it
    // was before the stack restarted it from genesis.
    @Test
    fun `reaches the stack's chains before the registry lists them`() = runTest {
        val directory = directory(
            registry = mapOf(OLD_ASSET_HUB to listOf("wss://asset-hub.old.example")),
            stack = listOf(stackChain("AssetHub", ASSET_HUB, rpc = listOf("wss://asset-hub.stack.example"))),
        )

        val expected = mapOf(
            OLD_ASSET_HUB.hexKey() to listOf("wss://asset-hub.old.example"),
            ASSET_HUB.hexKey() to listOf("wss://asset-hub.stack.example"),
        )
        assertEquals(expected, directory.resolve().endpoints)
    }

    // A stack that moves a chain to other nodes keeps its genesis, and the registry lists the old nodes until the chain
    // sync writes the stack's. The core reaches the chain where the stack runs it.
    @Test
    fun `the stack's nodes win for a chain the registry lists too`() = runTest {
        val directory = directory(
            registry = mapOf(ASSET_HUB to listOf("wss://asset-hub.old.example")),
            stack = listOf(stackChain("AssetHub", ASSET_HUB, rpc = listOf("wss://asset-hub.stack.example"))),
        )

        val expected = mapOf(ASSET_HUB.hexKey() to listOf("wss://asset-hub.stack.example"))
        assertEquals(expected, directory.resolve().endpoints)
    }

    // `canDial` also answers `featureSupported`, so a chain listed only with URLs the host connection cannot dial must
    // not be promised, and must not hide the nodes the registry offers for it.
    @Test
    fun `offers only the stack nodes a socket can dial`() = runTest {
        val directory = directory(
            registry = mapOf(PEOPLE to listOf("wss://people.old.example")),
            stack = listOf(
                stackChain(
                    "AssetHub",
                    ASSET_HUB,
                    rpc = listOf("https://asset-hub.stack.example", "wss://asset-hub.stack.example"),
                ),
                stackChain("People", PEOPLE, rpc = listOf("https://people.stack.example")),
            ),
        )

        val expected = mapOf(
            PEOPLE.hexKey() to listOf("wss://people.old.example"),
            ASSET_HUB.hexKey() to listOf("wss://asset-hub.stack.example"),
        )
        assertEquals(expected, directory.resolve().endpoints)
    }

    // CoreChainConnections dials a chain's endpoints in list order. Handed the stack's order, every user would start
    // on the stack's first node and the others would idle.
    @Test
    fun `spreads dials over a stack chain's nodes`() = runTest {
        val rpc = List(64) { "wss://asset-hub-$it.stack.example" }
        val directory = directory(registry = emptyMap(), stack = listOf(stackChain("AssetHub", ASSET_HUB, rpc = rpc)))

        val dialOrders = List(20) { directory.resolve().endpoints.getValue(ASSET_HUB.hexKey()) }

        assertEquals(setOf(rpc.sorted()), dialOrders.map { it.sorted() }.toSet())
        assertNotEquals("every resolve put the same endpoint first", 1, dialOrders.map { it.first() }.distinct().size)
    }

    private fun directory(registry: Map<ByteArray, List<String>>, stack: List<HostChain>): TrUAPIChainDirectory {
        val registered = registry.keys.map { genesis ->
            mockk<Chain> { every { genesisHash } returns genesis.toDataByteArray() }
        }
        val nodes = registry.mapKeys { (genesis, _) -> genesis.toDataByteArray() }
        return TrUAPIChainDirectory(
            chainRegistry = mockk<ChainRegistry> { every { currentChains } returns flowOf(registered) },
            hostApiInteractor = mockk<HostApiInteractor> {
                coEvery { chainNodes(any()) } answers { Result.success(nodes.getValue(firstArg<GenesisHash>())) }
            },
            stackServices = mockk { coEvery { services() } returns Result.success(launchedWith(stack)) },
            connectionSecrets = ConnectionSecrets.default(),
        )
    }

    private fun stackChain(role: String, genesisHash: ByteArray, rpc: List<String>) = HostChain(
        role = role,
        chainId = "preview-$role",
        genesisHash = genesisHash,
        rpc = rpc,
        cacheKey = "previewnet:2:${genesisHash.hexKey()}",
    )

    private fun launchedWith(chains: List<HostChain>) = StackServices(
        chains = chains,
        hopNodes = emptyList(),
        dub = "https://dub.example/",
        turn = "https://turn.example/",
        ipfsGateway = "https://ipfs.example/ipfs/",
        dotnsContentResolver = ByteArray(20) { 0x11 },
        dotnsRegistry = null,
        accountDataStore = null,
        coinageInstance = 0u,
        paymentAsset = null,
    )
}
