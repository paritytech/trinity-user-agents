package io.paritytech.polkadotapp.feature_splash_impl.presentation

import io.paritytech.polkadotapp.feature_device_sync_api.presentation.InstallationCheckRouter

interface SplashRouter : InstallationCheckRouter {
    fun openClaimUsername()

    fun openRegistrationQueue()

    fun openThemeSelection()
}
