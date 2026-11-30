package io.paritytech.polkadotapp.feature_sso_impl.data.model.scale.session

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.annotations.EnumIndex
import kotlinx.serialization.Serializable

/**
 * `Result<(), RotateSessionError>`, spelled out because the codec has no unit type for the `Ok` side.
 */
@Serializable
sealed interface SsoRotateSessionResultScale {
    @Serializable
    @EnumIndex(0)
    data object Ok : SsoRotateSessionResultScale

    @Serializable
    @EnumIndex(1)
    class Err(val error: SsoRotateSessionErrorScale) : SsoRotateSessionResultScale
}

@Serializable
sealed interface SsoRotateSessionErrorScale {
    @Serializable
    @EnumIndex(0)
    data object Unsupported : SsoRotateSessionErrorScale

    @Serializable
    @EnumIndex(1)
    data object Replaced : SsoRotateSessionErrorScale

    @Serializable
    @EnumIndex(2)
    class Rejected(val reason: String) : SsoRotateSessionErrorScale
}
