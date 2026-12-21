package io.paritytech.polkadotapp.chains.multiNetwork.chain.remote

import com.google.gson.Gson
import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainNodeRemote
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainRemote
import io.paritytech.polkadotapp.common.data.network.TestnetEnvironment
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.HostChain
import uniffi.truapi.StackServices
import java.io.IOException

private const val STACK_NODE = "wss://people.stack.example"

private val STACK_PEOPLE = HostChain(
    role = "People",
    chainId = "release-people",
    genesisHash = ByteArray(32) { 0xAB.toByte() },
    rpc = listOf(STACK_NODE),
    cacheKey = "0x4d43:1:abab",
)

private val REMOTE_CONFIG_CHAINS = """
    [
      {
        "chainId": "release-people",
        "genesisHash": "${"cd".repeat(32)}",
        "name": "People",
        "addressPrefix": 0,
        "assets": [],
        "nodes": [{ "url": "wss://people.old.example", "name": "Old People node" }]
      },
      {
        "chainId": "hydration",
        "name": "Hydration",
        "addressPrefix": 0,
        "assets": [],
        "nodes": [{ "url": "wss://hydration.example", "name": "Hydration node" }]
      }
    ]
""".trimIndent()

private val HYDRATION = remoteChain(
    chainId = "hydration",
    genesisHash = null,
    name = "Hydration",
    node = ChainNodeRemote(url = "wss://hydration.example", name = "Hydration node"),
)

class RemoteConfigChainFetcherTest {
    // The wallet has to reach a stack chain on the nodes the core runs it on, or the two would show different chains,
    // and start at a random one of them, so the app's users spread over them. The app's entry keeps how the chain
    // looks, and a chain outside the stack stays as Remote Config has it.
    @Test
    fun `a stack chain takes its nodes and genesis from the stack`() = runTest {
        val chains = fetcher().getChains()

        val stackPeople = remoteChain(
            chainId = "release-people",
            genesisHash = "ab".repeat(32),
            name = "People",
            node = ChainNodeRemote(url = STACK_NODE, name = STACK_NODE),
            nodeSelectionStrategy = "uniform",
        )
        assertEquals(listOf(stackPeople, HYDRATION), chains)
    }

    // An app that cannot read its stack services still syncs the chains Remote Config lists.
    @Test
    fun `without stack services the list stays as Remote Config has it`() = runTest {
        val chains = fetcher(stackChains = null).getChains()

        val remoteConfigPeople = remoteChain(
            chainId = "release-people",
            genesisHash = "cd".repeat(32),
            name = "People",
            node = ChainNodeRemote(url = "wss://people.old.example", name = "Old People node"),
        )
        assertEquals(listOf(remoteConfigPeople, HYDRATION), chains)
    }

    // The core writes the stack's HOP nodes into the Bulletin entry, and the app finds them there only if they decode
    // into the shape its own model reads.
    @Test
    fun `the Bulletin chain takes its HOP nodes from the stack`() = runTest {
        val bulletin = HostChain(
            role = "Bulletin",
            chainId = "release-bulletin",
            genesisHash = ByteArray(32) { 0xBB.toByte() },
            rpc = listOf("wss://bulletin.stack.example"),
            cacheKey = "0x4d43:1:bbbb",
        )
        val remoteConfigBulletin = """
            [{ "chainId": "release-bulletin", "name": "Bulletin", "addressPrefix": 0, "assets": [], "nodes": [] }]
        """.trimIndent()

        val chains = fetcher(
            remoteConfigChains = Result.success(remoteConfigBulletin),
            stackChains = listOf(bulletin),
            hopNodes = listOf("wss://hop.stack.example"),
        ).getChains()

        assertEquals(listOf(mapOf("hop" to listOf("wss://hop.stack.example"))), chains.map { it.externalApi })
    }

    // A list the app cannot read fails the read rather than hand the sync fewer chains, so the sync keeps the chains it
    // has, with their caches, and reads again.
    @Test
    fun `a list that cannot be read fails the read`() = runTest {
        val unread = fetcher(remoteConfigChains = Result.failure(IOException("offline")))
        val notAList = fetcher(remoteConfigChains = Result.success("{}"))

        val failed = listOf(unread, notAList).map { runCatching { it.getChains() }.isFailure }

        assertEquals(listOf(true, true), failed)
    }

    // The stack's rewrite keeps an entry outside the stack as it is, so only the app's own decoding catches a mistake
    // in one, and that also fails the read.
    @Test
    fun `a list only the app cannot decode fails the read`() = runTest {
        val undecodable = """
            [{ "chainId": "hydration", "name": "Hydration", "addressPrefix": "x", "assets": [], "nodes": [] }]
        """.trimIndent()

        val error = runCatching { fetcher(remoteConfigChains = Result.success(undecodable)).getChains() }
            .exceptionOrNull()

        assertEquals("Cannot parse chains from Remote Config", error?.message)
    }

    private fun fetcher(
        remoteConfigChains: Result<String> = Result.success(REMOTE_CONFIG_CHAINS),
        stackChains: List<HostChain>? = listOf(STACK_PEOPLE),
        hopNodes: List<String> = emptyList(),
    ) = RemoteConfigChainFetcher(
        remoteConfigService = mockk<RemoteConfigService> {
            coEvery { getSyncedString("chains_v2") } returns remoteConfigChains
        },
        stackServices = mockk {
            coEvery { services() } returns when (stackChains) {
                null -> Result.failure(IllegalStateException("no stack"))
                else -> Result.success(launchedWith(stackChains, hopNodes))
            }
        },
        gson = Gson(),
        environment = TestnetEnvironment.TESTNET,
    )
}

private fun launchedWith(chains: List<HostChain>, hopNodes: List<String>) = StackServices(
    chains = chains,
    hopNodes = hopNodes,
    dub = "https://dub.example/",
    turn = "https://turn.example/",
    ipfsGateway = "https://ipfs.example/ipfs/",
    dotnsContentResolver = ByteArray(20) { 0x11 },
    dotnsRegistry = null,
    accountDataStore = null,
    coinageInstance = 0u,
)

private fun remoteChain(
    chainId: String,
    genesisHash: String?,
    name: String,
    node: ChainNodeRemote,
    nodeSelectionStrategy: String? = null,
) = ChainRemote(
    chainId = chainId,
    genesisHash = genesisHash,
    name = name,
    assets = emptyList(),
    nodes = listOf(node),
    nodeSelectionStrategy = nodeSelectionStrategy,
    explorers = null,
    externalApi = null,
    addressPrefix = 0,
    types = null,
    options = null,
    parentId = null,
    additional = null,
)
