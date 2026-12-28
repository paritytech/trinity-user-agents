package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags

import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.RealRemoteConfigService
import kotlinx.coroutines.flow.Flow
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.CoreRemoteConfigState
import uniffi.truapi.CoreRemoteConfigValue
import javax.inject.Inject

class FeatureFlagsInteractor @Inject constructor(
    private val dataSource: RemoteConfigDataSource,
    private val remoteConfigService: RealRemoteConfigService,
) {
    val environment: String
        get() = dataSource.environmentSignal

    suspend fun firebaseInstallationId(): Result<String> = dataSource.firebaseInstallationId()

    fun flags(): Flow<List<CoreRemoteConfigState>> = remoteConfigService.observeStates()

    suspend fun setValue(key: CoreRemoteConfig, value: CoreRemoteConfigValue): Result<Unit> =
        remoteConfigService.setOverride(key, value)

    suspend fun clearOverrides(): Result<Unit> = remoteConfigService.clearOverrides()
}
