package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags

import io.paritytech.polkadotapp.tools_remoteconfig_api.CoreFeatureFlags
import io.paritytech.polkadotapp.tools_remoteconfig_api.FeatureFlag
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.flow.Flow
import javax.inject.Inject

class FeatureFlagsInteractor @Inject constructor(
    private val dataSource: RemoteConfigDataSource,
    private val coreFeatureFlags: CoreFeatureFlags,
) {
    val environment: String
        get() = dataSource.environmentSignal

    suspend fun firebaseInstallationId(): Result<String> = dataSource.firebaseInstallationId()

    fun flags(): Flow<List<FeatureFlag>> = coreFeatureFlags.observeFlags()

    suspend fun setValue(flag: FeatureFlag, value: Boolean): Result<Unit> = coreFeatureFlags.setOverride(flag.key, value)
}
