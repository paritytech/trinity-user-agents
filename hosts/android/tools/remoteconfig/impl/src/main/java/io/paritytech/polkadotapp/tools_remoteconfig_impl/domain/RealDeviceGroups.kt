package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain

import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.tools_remoteconfig_api.DeviceGroup
import io.paritytech.polkadotapp.tools_remoteconfig_api.DeviceGroups
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.onStart
import javax.inject.Inject

class RealDeviceGroups @Inject constructor(
    private val dataSource: RemoteConfigDataSource,
) : DeviceGroups {
    private val membershipChanges = MutableSharedFlow<Unit>(extraBufferCapacity = 1)

    override val environment: String
        get() = dataSource.environmentSignal

    override suspend fun installationId(): Result<String> = dataSource.installationId()

    override fun groups(): Flow<List<DeviceGroup>> {
        return merge(membershipChanges, dataSource.configUpdates().map { })
            .onStart { emit(Unit) }
            .map { reportedGroups() }
    }

    override suspend fun setMember(groupId: String, isMember: Boolean): Result<Unit> {
        return dataSource.setCustomSignal(SIGNAL_PREFIX + groupId, MEMBER_SIGNAL.takeIf { isMember })
            .flatMap { dataSource.sync() }
            .onSuccess { membershipChanges.emit(Unit) }
    }

    private suspend fun reportedGroups(): List<DeviceGroup> {
        return dataSource.keysWithPrefix(PARAMETER_PREFIX).sorted().map { parameter ->
            DeviceGroup(id = parameter.removePrefix(PARAMETER_PREFIX), isMember = dataSource.getBoolean(parameter))
        }
    }

    private companion object {
        const val PARAMETER_PREFIX = "device_group_"
        const val SIGNAL_PREFIX = "group_"
        const val MEMBER_SIGNAL = "true"
    }
}
