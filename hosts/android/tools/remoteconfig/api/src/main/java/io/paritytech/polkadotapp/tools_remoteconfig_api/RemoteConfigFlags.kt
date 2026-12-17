package io.paritytech.polkadotapp.tools_remoteconfig_api

import kotlinx.coroutines.flow.Flow

interface RemoteConfigFlags {
    /**
     * Value of the environment signal this build sends to Remote Config
     */
    val environment: String

    /**
     * Firebase installation id of this device, which a Remote Config condition can match
     */
    suspend fun installationId(): Result<String>

    /**
     * Every on/off value in Remote Config, with the value saved on this device applied over the one Firebase sent
     */
    fun flags(): Flow<List<RemoteConfigFlag>>

    /**
     * Makes [RemoteConfigService] return [value] for [key] on this device, whatever Firebase sends
     */
    suspend fun setValue(key: String, value: Boolean)
}

data class RemoteConfigFlag(val key: String, val value: Boolean, val remoteValue: Boolean)
