package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.GenesisHash
import io.paritytech.polkadotapp.chains.multiNetwork.connection.ConnectionSecrets
import io.paritytech.polkadotapp.chains.multiNetwork.connection.saturateNodeUrls
import io.paritytech.polkadotapp.chains.util.isWs
import io.paritytech.polkadotapp.common.data.stack.StackServicesProvider
import io.paritytech.polkadotapp.feature_products_impl.domain.hostApi.HostApiInteractor
import kotlinx.coroutines.flow.first
import uniffi.truapi.HostChain
import javax.inject.Inject

/**
 * How to reach the chains the host carries. The core asks on a thread where it
 * cannot block, so the endpoints are resolved once per session.
 */
class TrUAPIChainDirectory @Inject constructor(
    private val chainRegistry: ChainRegistry,
    private val hostApiInteractor: HostApiInteractor,
    private val stackServices: StackServicesProvider,
    private val connectionSecrets: ConnectionSecrets,
) {
    suspend fun resolve(): TrUAPIChains {
        val chains = runCatching { chainRegistry.currentChains.first() }.getOrDefault(emptyList())

        // Every registered chain: `chainConnect` and `featureSupported` both
        // answer from this map, so a product can reach any chain the host carries.
        val endpoints = chains.associate { chain ->
            chain.genesisHash.hexKey() to
                hostApiInteractor.chainNodes(chain.genesisHash).getOrDefault(emptyList())
        }
        // After the stack moves, the registry lists the chains the database kept from the last
        // launch until the chain sync writes the stack's, which can land after this snapshot.
        // It also leaves out a stack chain Remote Config has no entry for.
        val stackEndpoints = stackServices.services().getOrNull()?.chains.orEmpty()
            .associate { chain -> chain.genesisHash.hexKey() to dialUrls(chain) }
            .filterValues { it.isNotEmpty() }

        return TrUAPIChains(endpoints = endpoints + stackEndpoints)
    }

    // Treated as `chainNodes` treats a registered chain's nodes. Only those a socket can dial are kept, so `canDial`
    // promises no chain it cannot reach. They are shuffled rather than kept in the descriptor's order:
    // CoreChainConnections dials in list order, so the stack's first node would carry every user.
    private fun dialUrls(chain: HostChain): List<String> =
        chain.rpc.mapIndexed { order, url -> Chain.Node(chain.chainId, url, name = url, orderId = order) }
            .filter { it.isWs }
            .saturateNodeUrls(connectionSecrets)
            .map { it.saturatedUrl }
            .shuffled()
}

class TrUAPIChains(
    /** Genesis hash, lower-case hex, to its JSON-RPC endpoints in dial order. */
    val endpoints: Map<String, List<String>>,
) {
    /**
     * Whether `chainConnect` will dial this chain. Also the answer to
     * `featureSupported(Chain)`, so the host cannot promise a chain it refuses.
     */
    fun canDial(genesisHash: ByteArray): Boolean = !endpoints[genesisHash.hexKey()].isNullOrEmpty()
}

internal val EMPTY_CHAINS = TrUAPIChains(endpoints = emptyMap())

@OptIn(ExperimentalStdlibApi::class)
internal fun GenesisHash.hexKey(): String = value.toHexString()

@OptIn(ExperimentalStdlibApi::class)
internal fun ByteArray.hexKey(): String = toHexString()
