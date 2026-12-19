package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import kotlinx.coroutines.flow.StateFlow
import uniffi.truapi.CoreFlag

interface FeatureFlagsContract {
    val state: StateFlow<FeatureFlagsState>

    fun onBackClick()

    fun onFirebaseInstallationIdClick()

    fun onFlagToggled(flag: CoreFlag, value: Boolean)
}
