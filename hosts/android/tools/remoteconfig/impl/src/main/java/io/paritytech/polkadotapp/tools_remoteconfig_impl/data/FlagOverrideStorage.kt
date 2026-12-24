package io.paritytech.polkadotapp.tools_remoteconfig_impl.data

import io.paritytech.polkadotapp.common.data.storage.SingleValueStorageFactory
import io.paritytech.polkadotapp.common.data.storage.preferences.store.PreferencesSingleValueSerializer
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import kotlinx.serialization.builtins.MapSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json
import javax.inject.Inject

class FlagOverrideStorage @Inject constructor(
    factory: SingleValueStorageFactory,
    json: Json,
) {
    private val storage = factory.preferences(
        key = "remote_config_flag_overrides",
        serializer = PreferencesSingleValueSerializer.json(json, MapSerializer(String.serializer(), Boolean.serializer())),
        default = emptyMap(),
    )

    fun overridesFlow(): Flow<Map<String, Boolean>> = storage.valueFlow().map { it.orEmpty() }

    suspend fun overrides(): Map<String, Boolean> = storage.requireValue()

    suspend fun save(overrides: Map<String, Boolean>) = storage.saveValue(overrides)
}
