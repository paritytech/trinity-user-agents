package io.paritytech.polkadotapp.tools_remoteconfig_api

import kotlinx.coroutines.flow.Flow

interface DeviceGroups {
    /**
     * Value of the environment signal this build sends to Remote Config
     */
    val environment: String

    /**
     * Firebase installation id of this device, which a Remote Config condition can match
     */
    suspend fun installationId(): Result<String>

    /**
     * Groups defined in Remote Config, each with the membership Firebase last reported for this device
     */
    fun groups(): Flow<List<DeviceGroup>>

    /**
     * Joins or leaves [groupId], then refetches the config so that [groups] carries what Firebase decided
     */
    suspend fun setMember(groupId: String, isMember: Boolean): Result<Unit>
}

data class DeviceGroup(val id: String, val isMember: Boolean)
