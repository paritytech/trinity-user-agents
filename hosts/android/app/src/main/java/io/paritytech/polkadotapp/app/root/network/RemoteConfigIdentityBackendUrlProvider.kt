package io.paritytech.polkadotapp.app.root.network

import io.paritytech.polkadotapp.common.data.network.IdentityBackendUrlProvider
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import uniffi.truapi.CoreRemoteConfig
import javax.inject.Inject

class RemoteConfigIdentityBackendUrlProvider @Inject constructor(
    private val remoteConfigService: RemoteConfigService,
) : IdentityBackendUrlProvider {
    override suspend fun getBaseUrl(): Result<String> {
        return remoteConfigService.getSyncedString(CoreRemoteConfig.IDENTITY_BACKEND_URL)
    }
}
