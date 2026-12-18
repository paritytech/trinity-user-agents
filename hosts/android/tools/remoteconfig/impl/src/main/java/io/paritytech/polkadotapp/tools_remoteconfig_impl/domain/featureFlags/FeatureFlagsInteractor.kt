package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags

import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.FlagOverrideStorage
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onStart
import javax.inject.Inject

class FeatureFlagsInteractor @Inject constructor(
    private val dataSource: RemoteConfigDataSource,
    private val overrideStorage: FlagOverrideStorage,
) {
    val environment: String
        get() = dataSource.environmentSignal

    suspend fun firebaseInstallationId(): Result<String> = dataSource.firebaseInstallationId()

    fun flags(): Flow<List<FeatureFlag>> {
        val remoteValues = dataSource.configUpdates().map { }
            .onStart { emit(Unit) }
            .map { remoteValues() }

        return combine(remoteValues, overrideStorage.overridesFlow()) { remote, overrides ->
            remote.map { (key, remoteValue) ->
                FeatureFlag(key = key, value = overrides[key] ?: remoteValue, remoteValue = remoteValue)
            }
        }
    }

    suspend fun setValue(flag: FeatureFlag, value: Boolean) {
        val overrides = overrideStorage.overrides()

        overrideStorage.save(if (value == flag.remoteValue) overrides - flag.key else overrides + (flag.key to value))
    }

    private suspend fun remoteValues(): List<Pair<String, Boolean>> {
        return dataSource.keys().sorted().mapNotNull { key ->
            dataSource.getString(key).toBooleanStrictOrNull()?.let { remoteValue -> key to remoteValue }
        }
    }
}
