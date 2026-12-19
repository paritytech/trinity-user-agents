package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import androidx.compose.runtime.Immutable
import io.paritytech.polkadotapp.tools_remoteconfig_api.FeatureFlag
import kotlinx.collections.immutable.ImmutableList

@Immutable
data class FeatureFlagsState(
    val firebaseInstallationId: String,
    val environment: String,
    val flags: ImmutableList<FeatureFlag>,
)
