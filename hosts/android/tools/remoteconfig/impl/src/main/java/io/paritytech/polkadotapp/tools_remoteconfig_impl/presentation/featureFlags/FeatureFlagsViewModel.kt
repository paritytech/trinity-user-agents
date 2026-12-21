package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.clipboard.ClipboardService
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.presentation.ui.errors.UnexpectedPresentationError
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.tools_remoteconfig_impl.RemoteConfigRouter
import io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags.FeatureFlagsInteractor
import kotlinx.collections.immutable.persistentListOf
import kotlinx.collections.immutable.toImmutableList
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.stateIn
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.CoreRemoteConfigValue
import javax.inject.Inject

@HiltViewModel
class FeatureFlagsViewModel @Inject constructor(
    private val interactor: FeatureFlagsInteractor,
    private val router: RemoteConfigRouter,
    private val clipboardService: ClipboardService,
) : BaseViewModel(), FeatureFlagsContract {
    private val query = MutableStateFlow("")
    private val firebaseInstallationId = flowOf {
        interactor.firebaseInstallationId()
            .onFailure { showPresentationError(UnexpectedPresentationError(it)) }
            .getOrNull()
            .orEmpty()
    }.onStart { emit("") }

    override val state: StateFlow<FeatureFlagsState> = combine(
        firebaseInstallationId,
        interactor.flags(),
        query
    ) { firebaseInstallationId, flags, query ->
        val search = query.trim()
        FeatureFlagsState(
            firebaseInstallationId = firebaseInstallationId,
            environment = interactor.environment,
            query = query,
            flags = flags.filter { flag -> flag.name.contains(search, ignoreCase = true) }.toImmutableList(),
        )
    }.stateIn(
        this,
        SharingStarted.Eagerly,
        FeatureFlagsState(
            firebaseInstallationId = "",
            environment = interactor.environment,
            query = "",
            flags = persistentListOf(),
        )
    )

    override fun onBackClick() {
        router.back()
    }

    override fun onFirebaseInstallationIdClick() {
        clipboardService.setPrimaryClip(state.value.firebaseInstallationId)
    }

    override fun onQueryChanged(text: String) {
        query.value = text
    }

    override fun onClearOverridesConfirmed() = launchUnit {
        interactor.clearOverrides()
            .onFailure { showPresentationError(UnexpectedPresentationError(it)) }
    }

    override fun onValueEdited(key: CoreRemoteConfig, value: CoreRemoteConfigValue) = launchUnit {
        interactor.setValue(key, value)
            .onFailure { showPresentationError(UnexpectedPresentationError(it)) }
    }
}
