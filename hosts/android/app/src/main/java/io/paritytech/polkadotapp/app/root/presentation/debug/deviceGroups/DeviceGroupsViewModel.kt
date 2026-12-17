package io.paritytech.polkadotapp.app.root.presentation.debug.deviceGroups

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.app.root.presentation.root.RootRouter
import io.paritytech.polkadotapp.common.presentation.clipboard.ClipboardService
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.presentation.ui.errors.UnexpectedPresentationError
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.tools_remoteconfig_api.DeviceGroups
import kotlinx.collections.immutable.persistentListOf
import kotlinx.collections.immutable.toImmutableList
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.stateIn
import javax.inject.Inject

@HiltViewModel
class DeviceGroupsViewModel @Inject constructor(
    private val deviceGroups: DeviceGroups,
    private val router: RootRouter,
    private val clipboardService: ClipboardService,
) : BaseViewModel(), DeviceGroupsContract {
    private val changing = MutableStateFlow(false)

    private val installationId = flowOf {
        deviceGroups.installationId()
            .onFailure { showPresentationError(UnexpectedPresentationError(it)) }
            .getOrNull()
            .orEmpty()
    }.onStart { emit("") }

    override val state: StateFlow<DeviceGroupsState> = combine(
        installationId,
        deviceGroups.groups(),
        changing
    ) { installationId, groups, isChanging ->
        DeviceGroupsState(
            installationId = installationId,
            environment = deviceGroups.environment,
            groups = groups.toImmutableList(),
            isChanging = isChanging,
        )
    }.stateIn(
        this,
        SharingStarted.Eagerly,
        DeviceGroupsState(
            installationId = "",
            environment = deviceGroups.environment,
            groups = persistentListOf(),
            isChanging = false,
        )
    )

    override fun onBackClick() {
        router.back()
    }

    override fun onInstallationIdClick() {
        clipboardService.setPrimaryClip(state.value.installationId)
    }

    override fun onMembershipToggled(groupId: String, isMember: Boolean) = launchUnit {
        changing.value = true

        deviceGroups.setMember(groupId, isMember)
            .onFailure { showPresentationError(UnexpectedPresentationError(it)) }

        changing.value = false
    }
}
