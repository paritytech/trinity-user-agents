package io.paritytech.polkadotapp.chains.multiNetwork.chain.mappers

import com.google.gson.Gson
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainRemote
import io.paritytech.polkadotapp.common.utils.fromJson
import io.paritytech.polkadotapp.database.model.chain.JoinedChainInfo
import org.junit.Assert.assertEquals
import org.junit.Test

private const val FULL_ENTRY = """
    {
      "chainId": "release-asset-hub",
      "genesisHash": "abab",
      "name": "Asset Hub",
      "addressPrefix": 7,
      "assets": [
        { "assetId": 0, "symbol": "PAS", "precision": 10, "priceId": "paseo" },
        {
          "assetId": 4,
          "symbol": "PGAS",
          "precision": 12,
          "name": "Gas",
          "type": "statemine",
          "typeExtras": { "assetId": 2000000, "palletName": "Assets", "isSufficient": true }
        }
      ],
      "nodes": [],
      "explorers": [{ "name": "Explorer", "extrinsic": "https://explorer.example/{hash}" }],
      "types": { "url": "https://types.example", "overridesCommon": true },
      "options": ["ethereumBased", "testnet", "noSubstrateRuntime"],
      "additional": { "defaultBlockTime": 6000, "finalityGapIdeal": 3 }
    }
"""
private const val BARE_ENTRY = """
    { "chainId": "release-people", "genesisHash": "cdcd", "name": "People", "addressPrefix": 0, "assets": [], "nodes": [] }
"""

class LocalToRemoteChainMappersTest {
    private val gson = Gson()

    // The sync saves this entry again while Remote Config has none for the chain. A field lost on the way would change
    // the chain a little on that sync, such as an asset the balances can no longer read.
    @Test
    fun `an installed chain saved from its own entry stays as it is`() {
        val saved = listOf(FULL_ENTRY, BARE_ENTRY).map { save(gson.fromJson<ChainRemote>(it)) }

        val savedAgain = saved.map { save(mapLocalChainToRemoteEntry(it, gson)) }

        assertEquals(saved.map(::rows), savedAgain.map(::rows))
    }

    private fun save(entry: ChainRemote) = JoinedChainInfo(
        chain = mapRemoteChainToLocal(entry, oldChain = null, gson),
        nodes = emptyList(),
        assets = entry.assets.map { mapRemoteAssetToLocal(entry, it, gson, isEnabled = true) },
        explorers = mapRemoteExplorersToLocal(entry),
        externalApis = emptyList(),
    )

    private fun rows(saved: JoinedChainInfo) = Triple(saved.chain, saved.assets, saved.explorers)
}
