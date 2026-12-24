package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.featureFlags

data class FeatureFlag(val key: String, val remoteValue: Boolean, val override: Boolean?) {
    val value: Boolean
        get() = override ?: remoteValue
}
