package io.paritytech.polkadotapp.chains.multiNetwork.chain.mappers

import com.google.gson.Gson
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainAssetRemote
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainExplorerRemote
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainRemote
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainTypesInfo
import io.paritytech.polkadotapp.common.utils.fromJson
import io.paritytech.polkadotapp.database.model.chain.ChainAssetLocal
import io.paritytech.polkadotapp.database.model.chain.ChainLocal
import io.paritytech.polkadotapp.database.model.chain.JoinedChainInfo

/**
 * The Remote Config entry an installed chain was saved from. It has no nodes, parent or external APIs, since the stack
 * gives those. Saving it again leaves the rest of the chain as it is.
 */
fun mapLocalChainToRemoteEntry(installed: JoinedChainInfo, gson: Gson): ChainRemote = with(installed.chain) {
    ChainRemote(
        chainId = id,
        genesisHash = genesisHash,
        name = name,
        assets = installed.assets.map { mapLocalAssetToRemote(it, gson) },
        nodes = emptyList(),
        nodeSelectionStrategy = null,
        explorers = installed.explorers.map { ChainExplorerRemote(it.name, it.extrinsic, it.account, it.event) },
        externalApi = null,
        addressPrefix = prefix,
        types = types?.let { ChainTypesInfo(url = it.url, overridesCommon = it.overridesCommon) },
        options = remoteOptions(),
        parentId = null,
        additional = additional
            ?.let { gson.fromJson<Chain.Additional?>(it) }
            ?.let {
                mapOf(
                    DEFAULT_BLOCK_TIME to it.defaultBlockTimeMillis,
                    FINALITY_GAP_IDEAL to it.finalityGapIdeal,
                    FINALITY_GAP_OUTAGE to it.finalityGapOutage,
                )
            },
    )
}

private fun ChainLocal.remoteOptions(): Set<String> = setOfNotNull(
    ETHEREUM_OPTION.takeIf { isEthereumBased },
    TESTNET_OPTION.takeIf { isTestNet },
    NO_SUBSTRATE_RUNTIME.takeIf { !hasSubstrateRuntime },
)

private fun mapLocalAssetToRemote(asset: ChainAssetLocal, gson: Gson) = ChainAssetRemote(
    assetId = asset.id,
    symbol = asset.symbol,
    precision = asset.precision,
    priceId = asset.priceId,
    name = asset.name,
    type = asset.type,
    typeExtras = asset.typeExtras?.let { gson.fromJson<Map<String, Any?>?>(it) },
)
