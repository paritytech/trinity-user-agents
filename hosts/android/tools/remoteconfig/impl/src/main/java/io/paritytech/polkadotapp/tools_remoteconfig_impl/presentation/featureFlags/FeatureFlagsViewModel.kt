package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.clipboard.ClipboardService
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.loading.map
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.presentation.ui.errors.UnexpectedPresentationError
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.common.utils.withLoading
import io.paritytech.polkadotapp.tools_remoteconfig_impl.RemoteConfigRouter
import io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags.FeatureFlagsInteractor
import kotlinx.collections.immutable.toImmutableList
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.stateIn
import uniffi.truapi.CoreFlag
import javax.inject.Inject

@HiltViewModel
class FeatureFlagsViewModel @Inject constructor(
    private val interactor: FeatureFlagsInteractor,
    private val router: RemoteConfigRouter,
    private val clipboardService: ClipboardService,
) : BaseViewModel(), FeatureFlagsContract {
    private val firebaseInstallationId = flowOf {
        interactor.firebaseInstallationId()
            .onFailure { showPresentationError(UnexpectedPresentationError(it)) }
            .getOrNull()
            .orEmpty()
    }.onStart { emit("") }

    override val state: StateFlow<FeatureFlagsState> = combine(
        firebaseInstallationId,
        interactor.flags().withLoading()
    ) { firebaseInstallationId, flags ->
        FeatureFlagsState(
            firebaseInstallationId = firebaseInstallationId,
            environment = interactor.environment,
            flags = flags.map { declared -> declared.toImmutableList() },
        )
    }.stateIn(
        this,
        SharingStarted.Eagerly,
        FeatureFlagsState(
            firebaseInstallationId = "",
            environment = interactor.environment,
            flags = LoadingState.Loading,
        )
    )

    override fun onBackClick() {
        router.back()
    }

    override fun onFirebaseInstallationIdClick() {
        clipboardService.setPrimaryClip(state.value.firebaseInstallationId)
    }

    override fun onFlagToggled(flag: CoreFlag, value: Boolean) = launchUnit {
        interactor.setValue(flag, value)
            .onFailure { showPresentationError(UnexpectedPresentationError(it)) }
    }
}
