package io.paritytech.polkadotapp.feature_coinage_impl.data.config

import io.paritytech.polkadotapp.feature_coinage_api.domain.model.CoinageInstanceId
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import uniffi.truapi.CoreRemoteConfig
import javax.inject.Inject

class CoinageInstanceIdProvider @Inject constructor(
    private val remoteConfigService: RemoteConfigService,
) {
    suspend fun instanceId(): Result<CoinageInstanceId> {
        return remoteConfigService.getSyncedString(CoreRemoteConfig.COINAGE_INSTANCE_ID).mapCatching { raw ->
            raw.toUIntOrNull() ?: error("Malformed coinage instance id: $raw")
        }
    }
}
