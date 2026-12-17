package io.paritytech.polkadotapp.app.root.presentation.debug.featureFlags

import androidx.compose.runtime.Immutable
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigFlag
import kotlinx.collections.immutable.ImmutableList

@Immutable
data class FeatureFlagsState(
    val installationId: String,
    val environment: String,
    val flags: ImmutableList<RemoteConfigFlag>,
)
