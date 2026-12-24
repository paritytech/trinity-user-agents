package io.paritytech.polkadotapp.chains.multiNetwork.chain.remote

import com.google.gson.Gson
import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.chain.mappers.mapRemoteAssetToLocal
import io.paritytech.polkadotapp.chains.multiNetwork.chain.mappers.mapRemoteChainToLocal
import io.paritytech.polkadotapp.chains.multiNetwork.chain.mappers.mapRemoteNodesToLocal
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainAssetRemote
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainNodeRemote
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainRemote
import io.paritytech.polkadotapp.common.data.network.TestnetEnvironment
import io.paritytech.polkadotapp.database.model.chain.JoinedChainInfo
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
        "addressPrefix": 7,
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

class RemoteConfigChainFetcherTest {
    // The wallet has to reach a stack chain on the nodes the core runs it on, or the two would show different chains.
    // The entry keeps how the chain looks. A chain only Remote Config lists may belong to a network this stack has
    // left, so the app doesn't carry it.
    @Test
    fun `the chains are the stack's and look as Remote Config says`() = runTest {
        val chains = fetcher().getChains(installed = emptyList())

        assertEquals(listOf(remoteChain(name = "People", addressPrefix = 7, assets = emptyList())), chains)
    }

    // A stack can name a chain nobody listed in Remote Config, such as one of a local network. The app still has to
    // reach it, and pay fees on it in the network's native token.
    @Test
    fun `a chain without an entry gets the build's defaults`() = runTest {
        val onTestnet = fetcher(Result.success("[]")).getChains(installed = emptyList())
        val onPolkadot = fetcher(Result.success("[]"), environment = TestnetEnvironment.PRODUCTION).getChains(installed = emptyList())

        val testnet = listOf(remoteChain(name = "People", addressPrefix = 42, assets = listOf(native("PAS"))))
        val polkadot = listOf(remoteChain(name = "People", addressPrefix = 0, assets = listOf(native("DOT"))))
        assertEquals(listOf(testnet, polkadot), listOf(onTestnet, onPolkadot))
    }

    // One bad entry must not cost an installed app the chain's assets, since payments and chats need them. The nodes and
    // the genesis hash still come from the stack, or the app would stay on nodes the stack has left.
    @Test
    fun `an installed chain without an entry keeps its looks and takes the stack's nodes`() = runTest {
        val dollar = ChainAssetRemote(
            assetId = 1,
            symbol = "dotUSD",
            precision = 6,
            priceId = "usd",
            name = "Digital Dollar",
            type = "statemine",
            typeExtras = mapOf("assetId" to "0x01"),
        )
        val installed = installedChain(remoteChain(name = "People", addressPrefix = 7, assets = listOf(dollar)))

        val chains = fetcher(Result.success("[]")).getChains(listOf(installed))

        val expected = remoteChain(name = "People", addressPrefix = 7, assets = listOf(dollar))
            .copy(explorers = emptyList(), options = emptySet())
        assertEquals(listOf(expected), chains)
    }

    // The app looks for the HOP nodes on Bulletin, and shares metadata types through a chain's relay.
    @Test
    fun `the relay is the parent and Bulletin has the HOP nodes`() = runTest {
        val chains = fetcher(
            stackChains = listOf(stackChain("Relay", "release-relay"), STACK_PEOPLE, stackChain("Bulletin", "release-bulletin")),
            hopNodes = listOf("wss://hop.stack.example"),
        ).getChains(installed = emptyList())

        assertEquals(
            listOf(
                Triple("release-relay", null, null),
                Triple("release-people", "release-relay", null),
                Triple("release-bulletin", "release-relay", mapOf("hop" to listOf("wss://hop.stack.example"))),
            ),
            chains.map { Triple(it.chainId, it.parentId, it.externalApi) },
        )
    }

    // Without the stack's chains or a list the app can read, the read fails rather than hand the sync chains it made
    // up, so the sync keeps the ones it has.
    @Test
    fun `a stack or a list that cannot be read fails the read`() = runTest {
        val unread = listOf(
            fetcher(remoteConfigChains = Result.failure(IOException("offline"))),
            fetcher(remoteConfigChains = Result.success("")),
            fetcher(remoteConfigChains = Result.success("{}")),
            fetcher(services = Result.failure(IllegalStateException("no stack"))),
        )

        assertEquals(List(4) { true }, unread.map { runCatching { it.getChains(installed = emptyList()) }.isFailure })
    }

    // The stack has all a chain needs to run, so an entry the app cannot read, of any chain, must not keep the stack's
    // chains from it. A fresh install would have none.
    @Test
    fun `an entry that cannot be read is skipped`() = runTest {
        val unreadable = """{ "chainId": "hydration", "assets": "none" }"""
        val withoutName = """{ "chainId": "release-people", "addressPrefix": 7, "assets": [], "nodes": [] }"""

        val chains = listOf(REMOTE_CONFIG_CHAINS.replaceFirst("[", "[$unreadable,"), "[$withoutName]")
            .map { config -> fetcher(remoteConfigChains = Result.success(config)).getChains(installed = emptyList()) }

        val fromEntry = listOf(remoteChain(name = "People", addressPrefix = 7, assets = emptyList()))
        val fromDefaults = listOf(remoteChain(name = "People", addressPrefix = 42, assets = listOf(native("PAS"))))
        assertEquals(listOf(fromEntry, fromDefaults), chains)
    }

    private fun fetcher(
        remoteConfigChains: Result<String> = Result.success(REMOTE_CONFIG_CHAINS),
        stackChains: List<HostChain> = listOf(STACK_PEOPLE),
        hopNodes: List<String> = emptyList(),
        services: Result<StackServices> = Result.success(launchedWith(stackChains, hopNodes)),
        environment: TestnetEnvironment = TestnetEnvironment.TESTNET,
    ) = RemoteConfigChainFetcher(
        remoteConfigService = mockk<RemoteConfigService> {
            val key = if (environment == TestnetEnvironment.PRODUCTION) "chains" else "chains_v2"
            coEvery { getSyncedString(key) } returns remoteConfigChains
        },
        stackServices = mockk { coEvery { services() } returns services },
        gson = Gson(),
        environment = environment,
    )
}

/** [chain] as an earlier sync saved it, from a stack with another node and genesis hash. */
private fun installedChain(chain: ChainRemote): JoinedChainInfo {
    val earlier = chain.copy(
        genesisHash = "cd".repeat(32),
        nodes = listOf(ChainNodeRemote(url = "wss://people.old.example", name = "Old People node")),
    )
    return JoinedChainInfo(
        chain = mapRemoteChainToLocal(earlier, oldChain = null, Gson()),
        nodes = mapRemoteNodesToLocal(earlier),
        assets = earlier.assets.map { mapRemoteAssetToLocal(earlier, it, Gson(), isEnabled = true) },
        explorers = emptyList(),
        externalApis = emptyList(),
    )
}

private fun stackChain(role: String, chainId: String) =
    HostChain(role, chainId, genesisHash = ByteArray(32), rpc = emptyList(), cacheKey = chainId)

private fun native(symbol: String) =
    ChainAssetRemote(assetId = 0, symbol, precision = 10, priceId = null, name = null, type = null, typeExtras = null)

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

/** The stack's People chain as the sync gets it. */
private fun remoteChain(name: String, addressPrefix: Int, assets: List<ChainAssetRemote>) = ChainRemote(
    chainId = "release-people",
    genesisHash = "ab".repeat(32),
    name = name,
    assets = assets,
    nodes = listOf(ChainNodeRemote(url = STACK_NODE, name = STACK_NODE)),
    nodeSelectionStrategy = "uniform",
    explorers = null,
    externalApi = null,
    addressPrefix = addressPrefix,
    types = null,
    options = null,
    parentId = null,
    additional = null,
)
