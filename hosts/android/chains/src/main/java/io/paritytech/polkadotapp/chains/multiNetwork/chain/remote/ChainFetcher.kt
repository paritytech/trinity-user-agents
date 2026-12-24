package io.paritytech.polkadotapp.chains.multiNetwork.chain.remote

import com.google.gson.Gson
import com.google.gson.JsonElement
import io.paritytech.polkadotapp.chains.multiNetwork.chain.mappers.mapLocalChainToRemoteEntry
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainAssetRemote
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainNodeRemote
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainRemote
import io.paritytech.polkadotapp.common.data.network.TestnetEnvironment
import io.paritytech.polkadotapp.common.data.stack.StackServicesProvider
import io.paritytech.polkadotapp.common.utils.fromJson
import io.paritytech.polkadotapp.database.model.chain.JoinedChainInfo
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import timber.log.Timber
import javax.inject.Inject
import uniffi.truapi.HostChain

interface ChainFetcher {
    /** The chains to save over [installed], the ones the app has. */
    suspend fun getChains(installed: List<JoinedChainInfo>): List<ChainRemote>
}

private const val CONFIG_CHAINS_KEY = "chains_v2"
private const val CONFIG_CHAINS_KEY_PRODUCTION = "chains"

private const val NATIVE_ASSET_ID = 0
private const val NATIVE_PRECISION = 10
private const val GENERIC_ADDRESS_PREFIX = 42

/**
 * The chains of the Trinity stack the app launched on, so the wallet reaches each one on the nodes the core uses. The
 * entry Remote Config has under a chain's id says how the chain looks, such as its name, address prefix and assets. A
 * chain without an entry the app can read keeps the looks it was installed with, and a new one gets this build's
 * defaults. Entries for chains outside the stack are left out.
 */
class RemoteConfigChainFetcher @Inject constructor(
    private val remoteConfigService: RemoteConfigService,
    private val stackServices: StackServicesProvider,
    private val gson: Gson,
    private val environment: TestnetEnvironment
) : ChainFetcher {
    private val chainsKey = when (environment) {
        TestnetEnvironment.PRODUCTION -> CONFIG_CHAINS_KEY_PRODUCTION
        TestnetEnvironment.TESTNET, TestnetEnvironment.NIGHTLY -> CONFIG_CHAINS_KEY
    }

    override suspend fun getChains(installed: List<JoinedChainInfo>): List<ChainRemote> {
        val services = stackServices.services()
            .getOrElse { throw IllegalStateException("Cannot read the stack's services", it) }
        val entries = remoteEntries().associateBy { it.chainId }
        val installedById = installed.associateBy { it.chain.id }
        val relayId = services.chains.find { it.role == RELAY_ROLE }?.chainId

        return services.chains.map { chain ->
            val entry = entries[chain.chainId]
                ?: installedById[chain.chainId]?.let { mapLocalChainToRemoteEntry(it, gson) }
                ?: defaultEntry(chain)
            entry.copy(
                genesisHash = chain.genesisHash.toHexString(),
                nodes = chain.rpc.map { url -> ChainNodeRemote(url = url, name = url) },
                // Each app starts at a random node, so the apps on a stack spread over them.
                nodeSelectionStrategy = "uniform",
                parentId = relayId.takeIf { it != chain.chainId },
                // The app looks for the HOP nodes on the Bulletin chain.
                externalApi = services.hopNodes
                    .takeIf { chain.role == BULLETIN_ROLE && it.isNotEmpty() }
                    ?.let { hopNodes -> mapOf("hop" to hopNodes) },
            )
        }
    }

    // Remote Config gives an empty string for a key it does not have. That fails the read, so the sync keeps the names
    // and assets the app has rather than replace them with defaults.
    private suspend fun remoteEntries(): List<ChainRemote> {
        val config = remoteConfigService.getSyncedString(chainsKey)
            .getOrElse { throw IllegalStateException("Cannot fetch chains from Remote Config", it) }
        check(config.isNotBlank()) { "Remote Config has no $chainsKey" }

        val entries = try {
            gson.fromJson<List<JsonElement>>(config)
        } catch (e: Exception) {
            throw IllegalStateException("Cannot parse chains from Remote Config", e)
        }

        return entries.mapNotNull { entry ->
            runCatching { readEntry(entry) }
                .onFailure { Timber.w(it, "Skipping an entry of Remote Config's chain list") }
                .getOrNull()
        }
    }

    // Gson leaves a field the entry lacks null, whatever its Kotlin type. Copying the entry refuses those.
    private fun readEntry(entry: JsonElement): ChainRemote = gson.fromJson<ChainRemote>(entry.toString()).copy()

    private fun defaultEntry(chain: HostChain): ChainRemote {
        val isProduction = environment == TestnetEnvironment.PRODUCTION
        val native = ChainAssetRemote(
            assetId = NATIVE_ASSET_ID,
            symbol = if (isProduction) "DOT" else "PAS",
            precision = NATIVE_PRECISION,
            priceId = null,
            name = null,
            type = null,
            typeExtras = null,
        )
        return ChainRemote(
            chainId = chain.chainId,
            genesisHash = null,
            name = chain.role,
            assets = listOf(native),
            nodes = emptyList(),
            nodeSelectionStrategy = null,
            explorers = null,
            externalApi = null,
            addressPrefix = if (isProduction) 0 else GENERIC_ADDRESS_PREFIX,
            types = null,
            options = null,
            parentId = null,
            additional = null,
        )
    }

    private companion object {
        const val RELAY_ROLE = "Relay"
        const val BULLETIN_ROLE = "Bulletin"
    }
}
