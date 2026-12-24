package io.paritytech.polkadotapp.chains.multiNetwork.chain.remote

import com.google.gson.Gson
import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainAssetRemote
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainNodeRemote
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainRemote
import io.paritytech.polkadotapp.common.data.network.TestnetEnvironment
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ChainFacts
import uniffi.truapi.HeldAsset
import uniffi.truapi.HostChain
import uniffi.truapi.StackServices
import uniffi.truapi.Token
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

private val PAYS_IN_DOTUSD = ChainFacts(
    nativeToken = null,
    paymentAsset = HeldAsset(
        assetId = 65u,
        token = Token(symbol = "dotUSD", decimals = 6u),
        pallet = "Assets",
        key = "0x01",
    ),
)

class RemoteConfigChainFetcherTest {
    // The wallet has to reach a stack chain on the nodes the core runs it on, or the two would show different chains.
    // The entry keeps how the chain looks. A chain only Remote Config lists may belong to a network this stack has
    // left, so the app doesn't carry it.
    @Test
    fun `the chains are the stack's and look as Remote Config says`() = runTest {
        val chains = fetcher().getChains()

        assertEquals(listOf(remoteChain(name = "People", addressPrefix = 7, assets = emptyList())), chains)
    }

    // A stack can name a chain nobody listed in Remote Config, such as one of a local network. The app still has to
    // reach it, and pay fees on it in the network's native token.
    @Test
    fun `a chain without an entry gets the build's defaults`() = runTest {
        val onTestnet = fetcher(Result.success("[]")).getChains()
        val onPolkadot = fetcher(Result.success("[]"), environment = TestnetEnvironment.PRODUCTION).getChains()

        val testnet = listOf(remoteChain(name = "People", addressPrefix = 42, assets = listOf(native("PAS"))))
        val polkadot = listOf(remoteChain(name = "People", addressPrefix = 0, assets = listOf(native("DOT"))))
        assertEquals(listOf(testnet, polkadot), listOf(onTestnet, onPolkadot))
    }

    // The app looks for the HOP nodes on Bulletin, and shares metadata types through a chain's relay.
    @Test
    fun `the relay is the parent and Bulletin has the HOP nodes`() = runTest {
        val chains = fetcher(
            stackChains = listOf(stackChain("Relay", "release-relay"), STACK_PEOPLE, stackChain("Bulletin", "release-bulletin")),
            hopNodes = listOf("wss://hop.stack.example"),
        ).getChains()

        assertEquals(
            listOf(
                Triple("release-relay", null, null),
                Triple("release-people", "release-relay", null),
                Triple("release-bulletin", "release-relay", mapOf("hop" to listOf("wss://hop.stack.example"))),
            ),
            chains.map { Triple(it.chainId, it.parentId, it.externalApi) },
        )
    }

    // The app pays in the asset the chain holds now. An entry can still name the one from before the network was reset,
    // so only its name and price are kept, and a chain without an entry gets the asset too.
    @Test
    fun `the payment asset is as the chain describes it`() = runTest {
        val outdated = ChainAssetRemote(65, "OLD", 2, priceId = "usd", name = "Dollar", type = "statemine", typeExtras = null)
        val entry = Result.success("""
            [{ "chainId": "release-people", "name": "People", "addressPrefix": 7, "nodes": [],
               "assets": [${Gson().toJson(outdated)}] }]
        """.trimIndent())

        val assets = listOf(entry, Result.success("[]")).map { config ->
            fetcher(remoteConfigChains = config, facts = Result.success(mapOf("release-people" to PAYS_IN_DOTUSD)))
                .getChains().single().assets
        }

        val dotUsd = outdated.copy(
            symbol = "dotUSD",
            precision = 6,
            typeExtras = mapOf("assetId" to "0x01", "palletName" to "Assets"),
        )
        assertEquals(listOf(listOf(dotUsd), listOf(native("PAS"), dotUsd.copy(priceId = null, name = null))), assets)
    }

    // An entry can give the token of another network. With its decimals the app would show and send amounts that are off by
    // powers of ten. A chain whose entry lists no native asset shows none, and reading its token must not add one.
    @Test
    fun `the native asset takes the token its chain names`() = runTest {
        val listed = native("DOT").copy(priceId = "usd", name = "Polkadot")
        val other = ChainAssetRemote(3, "USDC", 6, priceId = null, name = null, type = "statemine", typeExtras = null)
        fun entry(vararg assets: ChainAssetRemote) = Result.success("""
            [{ "chainId": "release-people", "name": "People", "addressPrefix": 7, "nodes": [], "assets": ${Gson().toJson(assets)} }]
        """.trimIndent())
        val facts = Result.success(
            mapOf("release-people" to ChainFacts(nativeToken = Token(symbol = "PAS", decimals = 12u), paymentAsset = null)),
        )

        val assets = listOf(entry(listed, other), entry(other), Result.success("[]")).map { config ->
            fetcher(remoteConfigChains = config, facts = facts).getChains().single().assets
        }

        val fromChain = native("PAS").copy(precision = 12)
        assertEquals(
            listOf(listOf(listed.copy(symbol = "PAS", precision = 12), other), listOf(other), listOf(fromChain)),
            assets,
        )
    }

    // Without the stack's chains, what the core read of them, or a list the app can read, the read fails rather than hand the sync chains it made
    // up, so the sync keeps the ones it has.
    @Test
    fun `a stack, its facts or a list that cannot be read fails the read`() = runTest {
        val unread = listOf(
            fetcher(remoteConfigChains = Result.failure(IOException("offline"))),
            fetcher(remoteConfigChains = Result.success("")),
            fetcher(remoteConfigChains = Result.success("{}")),
            fetcher(services = Result.failure(IllegalStateException("no stack"))),
            fetcher(facts = Result.failure(IllegalStateException("no database"))),
        )

        assertEquals(List(5) { true }, unread.map { runCatching { it.getChains() }.isFailure })
    }

    // The stack has all a chain needs to run, so an entry the app cannot read, of any chain, must not keep the stack's
    // chains from it. A fresh install would have none.
    @Test
    fun `an entry that cannot be read is skipped`() = runTest {
        val unreadable = """{ "chainId": "hydration", "assets": "none" }"""
        val withoutName = """{ "chainId": "release-people", "addressPrefix": 7, "assets": [], "nodes": [] }"""

        val chains = listOf(REMOTE_CONFIG_CHAINS.replaceFirst("[", "[$unreadable,"), "[$withoutName]")
            .map { config -> fetcher(remoteConfigChains = Result.success(config)).getChains() }

        val fromEntry = listOf(remoteChain(name = "People", addressPrefix = 7, assets = emptyList()))
        val fromDefaults = listOf(remoteChain(name = "People", addressPrefix = 42, assets = listOf(native("PAS"))))
        assertEquals(listOf(fromEntry, fromDefaults), chains)
    }

    private fun fetcher(
        remoteConfigChains: Result<String> = Result.success(REMOTE_CONFIG_CHAINS),
        stackChains: List<HostChain> = listOf(STACK_PEOPLE),
        hopNodes: List<String> = emptyList(),
        services: Result<StackServices> = Result.success(launchedWith(stackChains, hopNodes)),
        facts: Result<Map<String, ChainFacts>> = Result.success(emptyMap()),
        environment: TestnetEnvironment = TestnetEnvironment.TESTNET,
    ) = RemoteConfigChainFetcher(
        remoteConfigService = mockk<RemoteConfigService> {
            val key = if (environment == TestnetEnvironment.PRODUCTION) "chains" else "chains_v2"
            coEvery { getSyncedString(key) } returns remoteConfigChains
        },
        stackServices = mockk {
            coEvery { services() } returns services
            coEvery { chainFacts() } returns facts
        },
        gson = Gson(),
        environment = environment,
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
    paymentAsset = null,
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
