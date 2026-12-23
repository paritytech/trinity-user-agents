package io.paritytech.polkadotapp.feature_splash_impl.presentation

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.feature_splash_api.presentation.SplashPassedObserver
import io.paritytech.polkadotapp.feature_splash_impl.domain.SplashInteractor
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import javax.inject.Inject
import kotlin.time.Duration.Companion.seconds

@HiltViewModel
class SplashViewModel @Inject constructor(
    private val interactor: SplashInteractor,
    private val router: SplashRouter,
    private val splashPassedObserver: SplashPassedObserver,
) : BaseViewModel(), SplashContract {
    val state: StateFlow<SplashState>
        field = MutableStateFlow<SplashState>(SplashState.Starting)

    init {
        launch { interactor.syncRemoteConfigWhenOnline() }

        val timeoutJob = launch {
            delay(5.seconds)
            state.value = SplashState.WaitingForNetwork
        }

        launch {
            // Another read in this launch would read the same stack, so a failure stays on screen with no retry.
            val hasServices = interactor.hasStackServices()
            if (hasServices) openFirstScreen()

            timeoutJob.cancel()
            state.value = if (hasServices) SplashState.Starting else SplashState.ServicesUnavailable
        }
    }

    private suspend fun openFirstScreen() {
        val status = interactor.observeAccountOnboardingStatus()
            .first()

        when {
            status.isOnboarded -> router.openInstallationCheck()
            status.isWaitingInQueue -> router.openRegistrationQueue()
            status.accountCreated -> router.openClaimUsername()
            else -> router.openThemeSelection()
        }

        splashPassedObserver.setSplashPassed()
    }
}
