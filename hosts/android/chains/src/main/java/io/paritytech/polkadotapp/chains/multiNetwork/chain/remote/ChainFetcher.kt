package io.paritytech.polkadotapp.chains.multiNetwork.chain.remote

import com.google.gson.Gson
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.model.ChainRemote
import io.paritytech.polkadotapp.common.data.network.TestnetEnvironment
import io.paritytech.polkadotapp.common.utils.fromJson
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import uniffi.truapi.CoreRemoteConfig
import javax.inject.Inject

interface ChainFetcher {
    suspend fun getChains(): List<ChainRemote>
}

class RemoteConfigChainFetcher @Inject constructor(
    private val remoteConfigService: RemoteConfigService,
    private val gson: Gson,
    environment: TestnetEnvironment
) : ChainFetcher {
    private val chainsKey = when (environment) {
        TestnetEnvironment.PRODUCTION -> CoreRemoteConfig.CHAINS
        TestnetEnvironment.TESTNET, TestnetEnvironment.NIGHTLY -> CoreRemoteConfig.CHAINS_V2
    }

    override suspend fun getChains(): List<ChainRemote> {
        val chainsConfig = getChainsRemote(chainsKey)
            ?: throw Throwable("Cannot fetch chains from Remote Config")
        return getChains(chainsConfig)
    }

    private suspend fun getChainsRemote(key: CoreRemoteConfig) =
        remoteConfigService.getSyncedString(key).getOrNull()

    private fun getChains(config: String): List<ChainRemote> {
        return try {
            gson.fromJson<List<ChainRemote>>(config)
        } catch (e: Exception) {
            throw Throwable("Cannot parse chains from Remote Config", e)
        }
    }
}
