package io.paritytech.polkadotapp.app.root.presentation.debug.deviceGroups

import kotlinx.coroutines.flow.StateFlow

interface DeviceGroupsContract {
    val state: StateFlow<DeviceGroupsState>

    fun onBackClick()

    fun onInstallationIdClick()

    fun onMembershipToggled(groupId: String, isMember: Boolean)
}
