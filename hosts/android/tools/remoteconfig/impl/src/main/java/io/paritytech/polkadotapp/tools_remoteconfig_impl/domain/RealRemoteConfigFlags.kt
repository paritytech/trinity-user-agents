package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain

import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigFlag
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigFlags
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.FlagOverrideStorage
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onStart
import javax.inject.Inject

class RealRemoteConfigFlags @Inject constructor(
    private val dataSource: RemoteConfigDataSource,
    private val overrideStorage: FlagOverrideStorage,
) : RemoteConfigFlags {
    override val environment: String
        get() = dataSource.environmentSignal

    override suspend fun installationId(): Result<String> = dataSource.installationId()

    override fun flags(): Flow<List<RemoteConfigFlag>> {
        val remoteValues = dataSource.configUpdates().map { }
            .onStart { emit(Unit) }
            .map { remoteValues() }

        return combine(remoteValues, overrideStorage.overridesFlow()) { remote, overrides ->
            remote.map { (key, remoteValue) ->
                RemoteConfigFlag(key = key, value = overrides[key] ?: remoteValue, remoteValue = remoteValue)
            }
        }
    }

    override suspend fun setValue(key: String, value: Boolean) {
        val overrides = overrideStorage.overrides()
        val isRemoteValue = dataSource.getBoolean(key) == value

        overrideStorage.save(if (isRemoteValue) overrides - key else overrides + (key to value))
    }

    private suspend fun remoteValues(): List<Pair<String, Boolean>> {
        return dataSource.keys().sorted().mapNotNull { key ->
            dataSource.getString(key).toBooleanStrictOrNull()?.let { remoteValue -> key to remoteValue }
        }
    }
}
