package io.paritytech.polkadotapp.feature_dotns_gateway_impl.data.config

import io.paritytech.polkadotapp.common.domain.model.hexToDataByteArray
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import io.paritytech.polkadotapp.tools_remoteconfig_api.getSyncedJsonObject
import uniffi.truapi.CoreRemoteConfig
import javax.inject.Inject

internal class RemoteConfigDotNsGatewayConfigProvider @Inject constructor(
    private val remoteConfigService: RemoteConfigService
) : DotNsGatewayConfigProvider {
    override suspend fun getConfig(): Result<DotNsGatewayConfig> {
        return remoteConfigService.getSyncedJsonObject<DotNsGatewayConfigRemote>(CoreRemoteConfig.DOT_NS_CONFIG)
            .mapCatching { it.toDomain() }
    }

    private fun DotNsGatewayConfigRemote.toDomain(): DotNsGatewayConfig {
        return DotNsGatewayConfig(
            popControllerAddress = popControllerAddress.hexToDataByteArray(),
            popResolverAddress = popResolverAddress.hexToDataByteArray()
        )
    }
}
