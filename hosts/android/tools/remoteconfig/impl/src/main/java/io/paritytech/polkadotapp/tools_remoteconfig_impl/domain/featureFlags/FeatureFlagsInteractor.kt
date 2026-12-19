package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags

import io.paritytech.polkadotapp.tools_remoteconfig_api.CoreFeatureFlags
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.flow.Flow
import uniffi.truapi.CoreFlag
import uniffi.truapi.CoreFlagState
import javax.inject.Inject

class FeatureFlagsInteractor @Inject constructor(
    private val dataSource: RemoteConfigDataSource,
    private val coreFeatureFlags: CoreFeatureFlags,
) {
    val environment: String
        get() = dataSource.environmentSignal

    suspend fun firebaseInstallationId(): Result<String> = dataSource.firebaseInstallationId()

    fun flags(): Flow<Result<List<CoreFlagState>>> = coreFeatureFlags.observeFlags()

    suspend fun setValue(flag: CoreFlag, value: Boolean): Result<Unit> = coreFeatureFlags.setOverride(flag, value)
}
