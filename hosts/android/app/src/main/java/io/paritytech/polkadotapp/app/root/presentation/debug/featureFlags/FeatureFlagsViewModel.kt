package io.paritytech.polkadotapp.app.root.presentation.debug.featureFlags

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.app.root.presentation.root.RootRouter
import io.paritytech.polkadotapp.common.presentation.clipboard.ClipboardService
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.presentation.ui.errors.UnexpectedPresentationError
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigFlags
import kotlinx.collections.immutable.persistentListOf
import kotlinx.collections.immutable.toImmutableList
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.stateIn
import javax.inject.Inject

@HiltViewModel
class FeatureFlagsViewModel @Inject constructor(
    private val remoteConfigFlags: RemoteConfigFlags,
    private val router: RootRouter,
    private val clipboardService: ClipboardService,
) : BaseViewModel(), FeatureFlagsContract {
    private val installationId = flowOf {
        remoteConfigFlags.installationId()
            .onFailure { showPresentationError(UnexpectedPresentationError(it)) }
            .getOrNull()
            .orEmpty()
    }.onStart { emit("") }

    override val state: StateFlow<FeatureFlagsState> = combine(
        installationId,
        remoteConfigFlags.flags()
    ) { installationId, flags ->
        FeatureFlagsState(
            installationId = installationId,
            environment = remoteConfigFlags.environment,
            flags = flags.toImmutableList(),
        )
    }.stateIn(
        this,
        SharingStarted.Eagerly,
        FeatureFlagsState(
            installationId = "",
            environment = remoteConfigFlags.environment,
            flags = persistentListOf(),
        )
    )

    override fun onBackClick() {
        router.back()
    }

    override fun onInstallationIdClick() {
        clipboardService.setPrimaryClip(state.value.installationId)
    }

    override fun onFlagToggled(key: String, value: Boolean) = launchUnit {
        remoteConfigFlags.setValue(key, value)
    }
}
