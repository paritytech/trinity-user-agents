package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import androidx.compose.runtime.Immutable
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import kotlinx.collections.immutable.ImmutableList
import uniffi.truapi.CoreFlagState

@Immutable
data class FeatureFlagsState(
    val firebaseInstallationId: String,
    val environment: String,
    val flags: LoadingState<ImmutableList<CoreFlagState>>,
)
