package io.paritytech.polkadotapp.app.root.presentation.debug.deviceGroups

import androidx.compose.runtime.Immutable
import io.paritytech.polkadotapp.tools_remoteconfig_api.DeviceGroup
import kotlinx.collections.immutable.ImmutableList

@Immutable
data class DeviceGroupsState(
    val installationId: String,
    val environment: String,
    val groups: ImmutableList<DeviceGroup>,
    val isChanging: Boolean,
)
