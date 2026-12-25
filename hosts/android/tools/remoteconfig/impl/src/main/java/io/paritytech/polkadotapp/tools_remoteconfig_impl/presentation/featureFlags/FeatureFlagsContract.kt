package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import kotlinx.coroutines.flow.StateFlow
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.CoreRemoteConfigValue

interface FeatureFlagsContract {
    val state: StateFlow<FeatureFlagsState>

    fun onBackClick()

    fun onFirebaseInstallationIdClick()

    fun onQueryChanged(text: String)

    fun onClearOverridesConfirmed()

    fun onValueEdited(key: CoreRemoteConfig, value: CoreRemoteConfigValue)
}
