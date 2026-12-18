package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags.FeatureFlag
import kotlinx.coroutines.flow.StateFlow

interface FeatureFlagsContract {
    val state: StateFlow<FeatureFlagsState>

    fun onBackClick()

    fun onFirebaseInstallationIdClick()

    fun onFlagToggled(flag: FeatureFlag, value: Boolean)
}
