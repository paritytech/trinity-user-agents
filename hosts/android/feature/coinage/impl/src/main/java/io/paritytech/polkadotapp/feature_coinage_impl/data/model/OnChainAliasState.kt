package io.paritytech.polkadotapp.feature_coinage_impl.data.model

import androidx.annotation.Keep
import kotlinx.serialization.Serializable

@Keep
@Serializable
sealed interface OnChainAliasState {
    @Keep
    @Serializable
    data object Locked : OnChainAliasState

    @Keep
    @Serializable
    data object Unloaded : OnChainAliasState
}
