package io.paritytech.polkadotapp.app.root.presentation.debug.featureFlags

import kotlinx.coroutines.flow.StateFlow

interface FeatureFlagsContract {
    val state: StateFlow<FeatureFlagsState>

    fun onBackClick()

    fun onInstallationIdClick()

    fun onFlagToggled(key: String, value: Boolean)
}
