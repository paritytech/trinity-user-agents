package io.paritytech.polkadotapp.tools_ipfs_impl.data.config

import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import uniffi.truapi.CoreRemoteConfig
import javax.inject.Inject

internal interface IpfsGatewayUrlProvider {
    suspend fun getGatewayUrl(): Result<String>
}

internal class RemoteConfigIpfsGatewayUrlProvider @Inject constructor(
    private val remoteConfigService: RemoteConfigService,
) : IpfsGatewayUrlProvider {
    override suspend fun getGatewayUrl(): Result<String> {
        return remoteConfigService.getSyncedString(CoreRemoteConfig.IPFS_GATEWAY_URL)
    }
}
